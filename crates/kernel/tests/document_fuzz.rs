//! Document-level fuzz harness (DEVELOPMENT.md rule 3): random document ops —
//! object edits, booleans, transforms, duplicate/delete, group/ungroup,
//! components, instances, definition-member edits (`apply_def_op`), 3D
//! Text placement (`place_text`), whole-document rescales
//! (`rescale_document`), and movable-axes moves (`set_axes`) — interleaved
//! undo/redo — over a document seeded with sketch-extruded boxes, with
//! torture mode on (the always-on validator panics at the offending op
//! instead of committing a violation).
//!
//! Invariants:
//! - after every op (applied or refused typed) every visible object validates
//!   and stays watertight;
//! - every undo/redo dispatch succeeds (DEVELOPMENT.md rule 9 — history
//!   replay is guard-exempt with proof; no failure signature is tolerated),
//!   with the single tolerated exception of a typed `RestoreConflicts`
//!   refusal against a plain (non-`PlaceTextCompound`) `CreatedObject` (see
//!   `is_known_inverse_guard_gap`) — a `PlaceTextCompound` 3D-Text placement
//!   is NOT exempted: `place_text` always retires its scratch sketch before
//!   returning, so that refusal path is expected to be unreachable from
//!   here, and its firing is treated as a genuine defect rather than
//!   silently swallowed;
//! - `save()` is deterministic, `load(save())` reproduces the same
//!   `state_hash`, after every op and at the post-sequence and maximal
//!   states;
//! - every detached sketch (`Sketch::detached`) an op does not itself edit
//!   is `==` before and after it (detached shapes §3.8): no plane draft,
//!   imprint, move, or extrusion ever arranges with one; after a detached
//!   draw or edit, the other detached sketches obey wireframe faces §16
//!   R34 instead: one the gesture's connected set does not reach is `==`,
//!   and one it reaches only loses loose line parts that went into a face
//!   the step made (take), its faces and curves kept (see
//!   `check_detached_untouched`);
//! - fully unwinding the document log and replaying it twice reproduces the
//!   same states up to tolerance-aware equivalence (canonical fingerprints).
//!   The canonical geometry writer makes save bytes independent of slot
//!   allocation (see `doc_replay_diverge_repro.rs`), but cycles are compared
//!   by fingerprint, not bytes, because baked translations round-trip with
//!   ulp noise (`fl(fl(x + d) - d) != x` — the DEVELOPMENT.md fp trap), and
//!   that noise is exactly what tolerance-aware equivalence exists for.
//! - locks (OW-1): Lock and Unlock any live node (definition members
//!   included), Unlock All, linked copies and joins over locked operands,
//!   and face drafts on frozen Objects (opened detached) run among the rest; beside the kernel's own commit audit,
//!   a node frozen before a forward step is still there after it, still
//!   frozen unless the step unlocked, and keeps its geometry where it
//!   stands, its name and its tags (`lock_oracle`).
//! - carried newer data (future-proof-files D29, `common::carry_oracle`):
//!   probe ops write data a build does not know into the document (by
//!   injecting it into saved bytes and loading them), clear it, touch the
//!   node that carries it, and copy it by the duplication paths. After
//!   every op the saved bytes are held to the carry rules from the
//!   harness's own per-entity digest of the public save bytes, a masked
//!   branch loads, edits, saves and reloads them, and every read-only node
//!   holds the lock oracle's refused set. `carry_gate_stream` is the
//!   reduced stream the previous-release gate reuses.

use kernel::trig;
use kernel::{
    Anchor, Annotation, BooleanOp, CapturedCurve, Document, DocumentError, FaceId, FollowMePath,
    KernelOp, KernelOpError, Material, MaterialId, MaterialScope, NodeId, ObjectId,
    PendingActionKind, Plane, Point3, PushPullError, RadialKind, Rgba8, SketchError,
    SketchRegionId, SweepOptions, Transform, UvFrame, Vec3,
};
use proptest::prelude::*;

use crate::common::blend_ops;
use crate::common::blend_twin;
use crate::common::carry_oracle;
use crate::face_arrangement_support;
use crate::lock_oracle;
use face_arrangement_support::{draw_loop, face_plane, group_faces, no_pinch};

/// Abstract document op; selectors resolve against live ids at apply time.
#[derive(Debug, Clone)]
enum DocOp {
    /// Push/pull the `face_sel`-th face of the `obj_sel`-th visible object.
    PushPull {
        obj_sel: usize,
        face_sel: usize,
        distance: f64,
    },
    /// Straight cut across a face of a visible object.
    SplitFace {
        obj_sel: usize,
        face_sel: usize,
        edge_a: usize,
        edge_b: usize,
        ta: f64,
        tb: f64,
    },
    /// Imprint a loop into a face of a visible object: a shrunk boundary
    /// copy, or (`staple: true`, quad faces) a concave U-shaped loop whose
    /// vertex average lies outside it — the hole-reassignment trap shape.
    SplitFaceInner {
        obj_sel: usize,
        face_sel: usize,
        shrink: f64,
        staple: bool,
    },
    /// Draw a triangle on a face of a visible object through the document's
    /// face-draw entry point, its corners snapped onto three distinct edges
    /// of the face's outer loop (or, `pull_in`, the third corner pulled
    /// toward the face's center so only two touch): the face-arrangement
    /// planner's touching-loop route.
    ImprintTouchingLoop {
        obj_sel: usize,
        face_sel: usize,
        edges: [usize; 3],
        ts: [f64; 3],
        pull_in: bool,
    },
    /// Draw a 24-gon on a face of a visible object with one vertex exactly
    /// on a side of the face's outer loop (at parameter `t`) and the rest
    /// inside, as the Circle tool does with its rim snapped onto an edge:
    /// a one-point touch, which lands as a disc face in a hole sharing that
    /// vertex with the outer loop (or a second circle `twin` touching the
    /// first at its far point: two holes sharing a vertex). The radius is
    /// `frac` of a size that fits a convex hole-free face; anywhere else a
    /// typed refusal or kept drawing is a correct answer.
    TangentCircle {
        obj_sel: usize,
        face_sel: usize,
        side: usize,
        t: f64,
        frac: f64,
        twin: bool,
    },
    /// A cut around the outside of an imprint, from one of its hole edges
    /// back to the same edge (a hole-anchored `split_face`), on a face of a
    /// visible object; a hole-free rectangular face first gets a centered
    /// half-size imprint, which makes the cut's acceptance deterministic.
    /// `merge_back` then deletes one of the cut's edges again — a merge
    /// across the hole boundary, which must restore the face (rule 3).
    HoleChord {
        obj_sel: usize,
        face_sel: usize,
        side: usize,
        ts: (f64, f64),
        frac: f64,
        merge_back: bool,
    },
    /// Draw a loop ACROSS one side of an imprint through the document's
    /// face-draw entry point — a quad, or (`circle`) a 24-gon turned so no
    /// vertex sits on the side, straddling it — so one piece cuts the
    /// imprint and the other cuts the face around it from the imprint's
    /// hole back to it (the planner's crossing route). A hole-free
    /// rectangular face first gets a centered half-size imprint, which
    /// makes acceptance deterministic; `from_inside` draws from the
    /// imprint rather than the face holding it.
    CrossingLoop {
        obj_sel: usize,
        face_sel: usize,
        side: usize,
        ts: (f64, f64),
        frac: f64,
        circle: bool,
        from_inside: bool,
    },
    /// On a hole-free rectangular face, two side-by-side imprints (which
    /// makes acceptance deterministic), then a loop drawn across both — a
    /// rectangle from inside one to inside the other, or (`circle`) a
    /// 24-gon centered in the gap reaching into both: its pieces between
    /// the imprints join their two holes (bridges), so the face is
    /// re-traced (stage 4). Must be accepted as four pieces.
    BridgeLoop {
        obj_sel: usize,
        face_sel: usize,
        ts: (f64, f64),
        frac: f64,
        circle: bool,
    },
    /// On a hole-free rectangular face, two side-by-side imprints and a
    /// rectangle flush between them (its pieces bridge the two holes, which
    /// merge into one), then Delete on the strip's top or bottom line: a
    /// merge across two separate runs, which splits the hole in two again.
    /// Both steps must be accepted.
    MultiRunMerge {
        obj_sel: usize,
        face_sel: usize,
        ts: (f64, f64),
        top: bool,
    },
    /// Delete (merge) an edge between two coplanar faces of a visible
    /// object — two outer loops, or an outer loop and a hole loop (a
    /// leftover's run along an imprint, or an imprint's own edge, refused as
    /// a whole-imprint dissolve). `from_features` picks a run the object's
    /// topology drawing unit of one of the object's drawing planes instead
    /// (`plane_units`), which a draft must erase whole. A merge or erase
    /// that commits must never leave a loop visiting a vertex twice.
    MergeCoplanar {
        obj_sel: usize,
        edge_sel: usize,
        from_features: bool,
    },
    /// Boolean between two distinct visible objects. A typed refusal is an
    /// accepted no-op: `DegenerateContact` for a measure-zero contact,
    /// `ArrangementFailed` for a meeting the arrangement cannot resolve,
    /// `ResultTooThin` for one that would leave a face under 10 nm wide,
    /// `EmptyResult` for an empty intersect or a total subtract, and
    /// `NothingRemoved` for a subtract whose operands do not overlap.
    Boolean {
        kind: u8,
        a_sel: usize,
        b_sel: usize,
    },
    /// Translate a visible object.
    Translate {
        obj_sel: usize,
        offset: (f64, f64, f64),
    },
    /// Duplicate a visible object with a translation placement.
    Duplicate {
        obj_sel: usize,
        offset: (f64, f64, f64),
    },
    /// A linked copy of a visible object: the object is wrapped as a linked
    /// set and the copy is a second placement of it.
    DuplicateLinked {
        obj_sel: usize,
        offset: (f64, f64, f64),
    },
    /// A NON-SIMILARITY transform (non-uniform scale) baked into a visible
    /// object — the class of transform `Annotation::reanchor` cannot carry
    /// a `RadialDimension`'s captured circle through (it would turn the
    /// circle into an ellipse) and, for a `LinearDimension` with only one
    /// touched anchor, cannot always re-derive a sane placement either.
    /// Every other transform DocOp here is a similarity (pure translation),
    /// so without this variant that whole detach class was unreachable.
    NonUniformScale {
        obj_sel: usize,
        factors: (f64, f64, f64),
    },
    /// An in-place reshape (`DocAction::Reshaped`, the snapshot undo the
    /// true-curves operations share), driven by its test spec: a uniform
    /// scale about the origin. The fingerprint cycle covers its undo/redo.
    Reshape {
        obj_sel: usize,
        scale: f64,
    },
    /// Fillet the `pick`-th sharp edge of the `obj_sel`-th visible object
    /// (`Document::blend_edges`, a `Reshaped` step); the radius is
    /// `radius_frac × 0.3 ×` the shortest edge at either end of it. With
    /// `logical`, the pick expands to its logical edge (a whole rim, a
    /// line–arc chain), as the Fillet tool picks.
    Blend {
        obj_sel: usize,
        pick: usize,
        radius_frac: f64,
        logical: bool,
    },
    /// Chamfer a sharp edge of the `obj_sel`-th visible object with
    /// unequal setbacks, so its record keeps a side for every edge
    /// (`blend_ops`).
    ChamferUneven {
        obj_sel: usize,
        chamfer: blend_ops::UnevenChamfer,
    },
    /// Resize the `pick`-th blend to an uneven chamfer of `factor ×` its
    /// size.
    ResizeUneven {
        obj_sel: usize,
        pick: usize,
        factor: f64,
        ratio: f64,
        flip: bool,
    },
    /// Remove the `pick`-th blend of the `obj_sel`-th visible object.
    RemoveBlend {
        obj_sel: usize,
        pick: usize,
    },
    /// Resize the `pick`-th blend by `factor`.
    ResizeBlend {
        obj_sel: usize,
        pick: usize,
        factor: f64,
    },
    /// Deform the `obj_sel`-th visible object about its bounding box along
    /// world z (`Document::deform`, a `Reshaped` step): mode 0 twists by
    /// `amount_frac × 90°`, 1 bends by `amount_frac × 60°`, 2 tapers to
    /// `1 − amount_frac / 2`. A refusal (self-intersection, an open
    /// object) leaves the document as it was.
    Deform {
        obj_sel: usize,
        mode: u8,
        amount_frac: f64,
    },
    /// Draw a small triangle on the plane of the `face_sel`-th face of the
    /// `obj_sel`-th visible object — a loose drawing strictly inside the
    /// face, around its interior point — and own it by that object
    /// (`set_sketch_object_owner`), so every later op (transforms,
    /// booleans, slices, push/pull, duplicates, deletes, sessions,
    /// undo/redo) runs against documents holding object-owned sketches.
    /// A face too small or too awkward for a clear interior point is an
    /// accepted no-op.
    OwnSketch {
        obj_sel: usize,
        face_sel: usize,
        turn: f64,
    },
    /// Delete the `node_sel`-th top-level node.
    Delete {
        node_sel: usize,
    },
    /// Group the first `count` top-level nodes.
    Group {
        count: usize,
    },
    /// Ungroup the `group_sel`-th group.
    Ungroup {
        group_sel: usize,
    },
    /// Make a component from the `node_sel`-th top-level node.
    MakeComponent {
        node_sel: usize,
    },
    /// Place another instance of the `comp_sel`-th component, at a pose
    /// composed as rotate-then-scale-then-translate. `scale` is sometimes
    /// uniform and sometimes not (`arb_scale`), so both a similarity pose
    /// (the def-owned-sketch bake in `ExplodeInstance`/`MakeUnique` succeeds)
    /// and a non-uniform one (the sketch bake refuses typed with
    /// `CannotExplodeNonUniformScale`) are fuzz-reachable — previously this
    /// op only ever produced an identity-linear (translation-only) pose.
    PlaceInstance {
        comp_sel: usize,
        axis: (f64, f64, f64),
        angle: f64,
        scale: Vec3,
        offset: (f64, f64, f64),
    },
    /// Explode the `inst_sel`-th instance back into loose objects.
    ExplodeInstance {
        inst_sel: usize,
    },
    /// Push/pull a face of a definition MEMBER via `apply_def_op` — the
    /// shared-geometry edit path, recorded as `DocAction::DefObjectOp`.
    /// Covers happy-path def-op do/undo/redo interleavings (previously
    /// never fuzzed). The REFUSED-replay push-back is NOT reachable from
    /// here: recorded-only sequences unwind in LIFO order, so a recorded
    /// wall is always pristine again by the time its unbuild replays — the
    /// refusal needs an unrecorded (bypass) edit and is pinned by the
    /// `refused_def_object_op_*_pushes_the_action_back` unit specs in
    /// `document.rs` instead.
    DefOp {
        comp_sel: usize,
        member_sel: usize,
        face_sel: usize,
        distance: f64,
    },
    /// Draw a fixed 1×1 rectangle through the `inst_sel`-th instance
    /// (component-edit-parity.md phase K1: `begin_sketch_on_plane_in_instance`
    /// maps the ground plane through the pose⁻¹) and extrude it by `distance`
    /// (`extrude_region_in_instance`, mapped through the pose along the
    /// drawing's normal) — a shared-geometry BIRTH, unlike `DefOp`'s edit of
    /// an existing member. A degenerate rectangle is filtered by the strategy
    /// below; a typed refusal is an accepted no-op, not a fuzz failure (same
    /// treatment as every other typed refusal in this harness).
    DrawAndExtrudeInInstance {
        inst_sel: usize,
        distance: f64,
    },
    /// [`DocOp::DrawAndExtrudeInInstance`]'s draw-only half (component-edit-
    /// parity.md phase K1 follow-up): draws the same fixed 1×1 rectangle
    /// through the `inst_sel`-th instance but never extrudes it, so the
    /// def-owned sketch survives LIVE (un-extruded) across later steps —
    /// the only way `MakeUnique`/`ExplodeInstance` ever encounter one to
    /// clone/bake. Wrapped in its own sketch gesture (unlike
    /// `DrawAndExtrudeInInstance`, which folds the whole draw into the
    /// extrude's `CreatedObject` undo step instead), so the draw is its own
    /// undoable action too.
    DrawInInstance {
        inst_sel: usize,
    },
    /// Delete the `member_sel`-th LIVE member of the `comp_sel`-th
    /// component (`delete_def_member`) — refuses typed on a definition's
    /// last live member, an accepted no-op here exactly like every other
    /// typed refusal.
    DeleteDefMember {
        comp_sel: usize,
        member_sel: usize,
    },
    /// Detach the `inst_sel`-th instance onto its own private definition
    /// copy (`make_unique`) — covers the definition-member AND def-owned-
    /// sketch clone paths (component-edit-parity.md phase K1 follow-up) and
    /// their undo/redo.
    MakeUnique {
        inst_sel: usize,
    },
    /// Creates a construction guide line (`Document::add_guide_line`) through
    /// an arbitrary point with an arbitrary non-degenerate direction. Added
    /// so the `decode_guide` verbatim-direction fix (the sibling of the
    /// sketch-plane decode drift bug: a guide's stored direction is already
    /// unit at creation, so renormalizing it again on load flips low
    /// mantissa bits) stays fuzz-reachable through `check_persistence`'s
    /// state_hash save/load round trip.
    AddGuideLine {
        origin: (f64, f64, f64),
        direction: (f64, f64, f64),
    },
    /// Moves the `guide_sel`-th live guide through a rigid pose
    /// (`Document::transform_guide`): the undo/redo of its exact geometry
    /// and the save/load round trip of a rotated direction.
    MoveGuide {
        guide_sel: usize,
        axis: (f64, f64, f64),
        angle: f64,
        offset: (f64, f64, f64),
    },
    /// Copies the `guide_sel`-th live guide `count` times along a
    /// translation (`Document::duplicate_guide_array`, Move's copy and
    /// array on a guide).
    CopyGuide {
        guide_sel: usize,
        offset: (f64, f64, f64),
        count: u32,
    },
    /// Boolean between the `a_sel`-th and `b_sel`-th LIVE members of the
    /// `comp_sel`-th component (`boolean_in_component`, component-edit-
    /// parity.md phase K2) — the shared-geometry combine, replacing both
    /// operands with a new member. `a_sel == b_sel` (same live member) is an
    /// accepted typed no-op (`DegenerateContact`), like the world `Boolean`
    /// op's own `a_sel == b_sel` case; so is a subtract between members
    /// that do not overlap (`NothingRemoved`).
    BooleanInComponent {
        comp_sel: usize,
        kind: u8,
        a_sel: usize,
        b_sel: usize,
    },
    /// Slices the `member_sel`-th LIVE member of the `inst_sel`-th
    /// instance's definition by an arbitrary WORLD-space plane
    /// (`slice_def_member`, phase K2), mapped through the instance's pose⁻¹.
    /// A degenerate direction or a plane that misses the solid is an
    /// accepted typed no-op.
    SliceDefMember {
        inst_sel: usize,
        member_sel: usize,
        origin: (f64, f64, f64),
        direction: (f64, f64, f64),
    },
    /// Bakes a WORLD-space rotate-then-scale-then-translate gesture into the
    /// `member_sel`-th LIVE member of the `inst_sel`-th instance's
    /// definition (`transform_def_member`, phase K2), conjugated through the
    /// instance's pose. `scale` is sometimes uniform and sometimes not
    /// (`arb_scale`) — unlike `extrude_region_in_instance`'s scalar
    /// distance, a full affine conjugation is never ambiguous, so a
    /// non-uniformly-scaled instance is exercised here as an ordinary
    /// success path, not a refusal.
    TransformDefMember {
        inst_sel: usize,
        member_sel: usize,
        axis: (f64, f64, f64),
        angle: f64,
        scale: Vec3,
        offset: (f64, f64, f64),
    },
    /// Sweeps a fixed small profile, drawn fresh through the `inst_sel`-th
    /// instance, around the `face_sel`-th face of the `member_sel`-th LIVE
    /// member of that SAME instance's definition (`follow_me_in_instance`
    /// with a `FaceLoop` path, phase K2) — the shared-geometry Follow Me
    /// birth. `stop_len`, when present, is a WORLD-space partial-sweep
    /// length; under a non-uniformly-scaled instance it is an accepted
    /// typed no-op (`AmbiguousInstanceScale`), exactly like
    /// `DrawAndExtrudeInInstance`'s `distance`.
    FollowMeAroundMemberFaceInInstance {
        inst_sel: usize,
        member_sel: usize,
        face_sel: usize,
        stop_len: Option<f64>,
    },
    /// Follow Me along a path drawn in a fresh sketch, with the profile
    /// drawn square to the path's start in another (the real gesture:
    /// draw a profile, pick a path). `inst: None` works in the world,
    /// `Some(_)` inside that instance's definition (an instance is made
    /// from `pose` when none exists). `entry % 5`: `follow_me`,
    /// `follow_me_to` (always with a stop), `follow_me_with`,
    /// `follow_me_grouped`, `follow_me_grouped_with` (a group is made
    /// when none exists); in an instance every entry is
    /// `follow_me_in_instance_with`. `shape % 3`: an open polyline of up
    /// to three segments (turns up to hairpins), a closed rectangle, a
    /// drawn circle (a lathe, its profile touching or crossing the axis per
    /// `lathe`). `tilt % 4` stands the path's plane up (flat, 30, 60, 90
    /// degrees), `heading` picks an axis or any direction in it, `skew`
    /// leans the profile off square, `pshape % 3` is a rectangle, a
    /// circle (a pipe) or a rectangle with a hole. Twist and end scale
    /// ride only on open paths. `bad % 4` asks for a refusal on purpose
    /// and holds the kernel to it: 1 twist or scale on a closed path
    /// (`TwistNeedsOpenPath`), 2 a negative stop on an open path, 3 a
    /// stop of nothing (`EmptyPath`).
    FollowAlongSketch {
        inst: Option<usize>,
        pose: PoseSeed,
        shape: u8,
        start: (i32, i32),
        heading: u8,
        lens: [u8; 3],
        turns: [u8; 2],
        segs: usize,
        t: f64,
        prof: (f64, f64, f64),
        attach: bool,
        entry: u8,
        stop: Option<f64>,
        twist: f64,
        end_scale: f64,
        group_sel: usize,
        tilt: u8,
        skew: f64,
        pshape: u8,
        lathe: u8,
        bad: u8,
    },
    /// Follow Me around the outer loop of a face (a molding), the profile
    /// a sketch region drawn across one rim edge. `inst: None` is the
    /// world (`follow_me`, `follow_me_merged`, `follow_me_merged_with`,
    /// picked by `entry % 3`); `Some(_)` the same inside that instance's
    /// definition (`follow_me_in_instance_with`,
    /// `follow_me_merged_in_instance`,
    /// `follow_me_merged_in_instance_with`). The merging entries carve or
    /// add to the face's own solid.
    FollowAroundFace {
        inst: Option<usize>,
        pose: PoseSeed,
        obj_sel: usize,
        face_sel: usize,
        edge_sel: usize,
        t: f64,
        prof: (f64, f64, f64, f64),
        entry: u8,
        stop: Option<f64>,
    },
    /// Follow Me with a solid FACE as the profile. The path is either a
    /// one or two segment sketch chain leaving the face along its normal
    /// (`path_face: None`), or the outer loop of another face:
    /// `Some((obj_sel, face_sel, adjacent))`, where `adjacent` takes a face
    /// of the profile's own solid that shares an edge with it (the merge
    /// of design 3b, at a perpendicular seam), else any face of any
    /// object. `inst: None` calls `follow_me_face` / `follow_me_face_with`
    /// (`entry % 2`); `Some(_)` the matching `_in_instance` forms.
    FollowFromFace {
        inst: Option<usize>,
        pose: PoseSeed,
        obj_sel: usize,
        face_sel: usize,
        path_face: Option<(usize, usize, bool)>,
        back: bool,
        len: (f64, f64),
        turn: bool,
        entry: u8,
        stop: Option<f64>,
        twist: f64,
        end_scale: f64,
    },
    /// Ctrl/Cmd push/pull: extrude a face's boundary into a NEW object
    /// (`extrude_face_as_new_object`, or `_in_instance` with `inst`).
    ExtrudeFaceAsNew {
        inst: Option<usize>,
        pose: PoseSeed,
        obj_sel: usize,
        face_sel: usize,
        distance: f64,
    },
    /// Places 3D Text: a glyph-like ring+counter (a rect with a smaller
    /// rect hole, mirroring `document.rs`'s `glyph_o_sketch` unit-test
    /// fixture) at a fuzzed ground position, selecting only the ring as
    /// fill. `place_text` always retires (hides) its scratch sketch before
    /// returning — the unselected counter/hole region included — so there
    /// is no live residue of this op for any later op to reach or disturb.
    PlaceText {
        x: f64,
        y: f64,
        depth: f64,
    },
    /// Uniformly rescale the whole document about the world origin
    /// (tool-parity §3 — the Tape Measure "resize the model" flow).
    Rescale {
        factor: f64,
    },
    /// Move the document's drawing axes (tool-parity §4) to an arbitrary
    /// orthonormal right-handed frame: `axis`/`angle` describe a rotation
    /// applied to the identity basis, which is always orthonormal and
    /// right-handed by construction (a pure rotation preserves both), so
    /// this can never refuse.
    SetAxes {
        origin: (f64, f64, f64),
        axis: (f64, f64, f64),
        angle: f64,
    },
    /// Re-express the `comp_sel`-th component in a rotated, moved frame
    /// (`rebase_definition`): world geometry stays put, every placement is
    /// compensated. A rotated identity basis is always valid, so only an
    /// open session or a stale definition refuses.
    RebaseDefinition {
        comp_sel: usize,
        origin: (f64, f64, f64),
        axis: (f64, f64, f64),
        angle: f64,
    },
    /// Mirror the `inst_sel`-th instance across its local axis `axis % 3`
    /// (`flip_instance`).
    FlipInstance {
        inst_sel: usize,
        axis: u8,
    },
    /// Add a linear dimension anchored on two of the `obj_sel`-th visible
    /// object's own vertices (exercises re-anchoring: later transforms/
    /// deletes on `obj_sel` touch this annotation).
    AddLinearDimension {
        obj_sel: usize,
        v_a: usize,
        v_b: usize,
        offset: (f64, f64, f64),
    },
    /// Add a radial dimension anchored on one of the `obj_sel`-th visible
    /// object's own vertices, with a synthetic captured circle (the kernel
    /// never cross-validates the curve against the object's actual
    /// geometry — see `Document::add_radial_dimension`) — exercises the
    /// non-similarity-transform detach path this DocOp family previously
    /// left unreachable.
    AddRadialDimension {
        obj_sel: usize,
        v_sel: usize,
        radius: f64,
        leader: (f64, f64, f64),
    },
    /// Add a free-floating leader text (no anchored node — never
    /// re-anchored, never detaches; the control case beside the anchored
    /// variants above).
    AddLeaderText {
        p: (f64, f64, f64),
    },
    /// Delete the `ann_sel`-th live annotation.
    DeleteAnnotation {
        ann_sel: usize,
    },
    /// Replace the `ann_sel`-th live annotation's text/override in place,
    /// keeping its kind and anchors — `update_annotation`'s "same variant"
    /// contract. A text-only edit like this one leaves `detached` exactly as
    /// it was (only a change to an anchor/geometry field clears it — see
    /// `Document::update_annotation`'s doc comment).
    UpdateAnnotationText {
        ann_sel: usize,
        text: String,
    },
    /// Paint the `face_sel`-th face of the `obj_sel`-th visible object.
    /// `mat_sel` indexes the fixed 3-material palette PLUS the unpainted
    /// sentinel (`mat_sel % 4`, last slot = `None`).
    PaintFace {
        obj_sel: usize,
        face_sel: usize,
        mat_sel: usize,
    },
    /// Set the `obj_sel`-th visible object's base material (same `mat_sel`
    /// convention as `PaintFace`).
    SetObjectMaterial {
        obj_sel: usize,
        mat_sel: usize,
    },
    /// `replace_material` — Shift-click "replace everywhere" (`object_scope:
    /// false` = whole document) or Ctrl/Cmd+Shift (`true` = confined to the
    /// `obj_sel`-th visible object). `from_sel`/`to_sel` use the same
    /// `mat_sel` convention (3 materials + the unpainted sentinel), so `from`
    /// is exercised as both a real material and the sentinel.
    ReplaceMaterial {
        object_scope: bool,
        obj_sel: usize,
        from_sel: usize,
        to_sel: usize,
    },
    /// `set_face_uv_frame` — Position Texture's kernel commit (paint-tool
    /// design §3). `frame_sel` indexes a small fixed set of sample frames
    /// PLUS `None` (see `pick_uv_frame`), same modulo convention as
    /// `pick_material`.
    SetFaceUvFrame {
        obj_sel: usize,
        face_sel: usize,
        frame_sel: usize,
    },
    /// A face or edge attribute dictionary write (docs/agents/HEW_API.md
    /// §8): on the `elem_sel`-th face (`edge: false`) or edge of the
    /// `obj_sel`-th visible object, `op_sel` picks a key write (small int,
    /// or a nested value), a key delete, or a whole-namespace delete
    /// (the deletes refuse typed when there is nothing to delete). Later
    /// structural ops carry the dictionaries by the per-site rules, and
    /// every committed state must reopen with them.
    ElementAttr {
        obj_sel: usize,
        elem_sel: usize,
        edge: bool,
        op_sel: usize,
    },
    /// `set_material_name` on the `mat_sel`-th seeded material (same
    /// `mat_sel` convention; the sentinel slot is a no-op). A deleted
    /// material refuses typed — exercised because `DeleteMaterial` below
    /// can precede this.
    RenameMaterial {
        mat_sel: usize,
        name: String,
    },
    /// `delete_material` on the `mat_sel`-th seeded material: clears every
    /// reference (tombstoned rows included) and tombstones the handle. The
    /// global `Undo` brings it back, so later material ops see both live
    /// and deleted handles.
    DeleteMaterial {
        mat_sel: usize,
    },
    /// `delete_definition` on the `comp_sel`-th live definition — every
    /// world instance plus the definition as one entry, or a typed refusal
    /// when a live definition nests it.
    DeleteDefinition {
        comp_sel: usize,
    },
    /// `purge_unused` — one labeled entry (or nothing when idle).
    PurgeUnused,
    /// Lock (or unlock) the `node_sel`-th live node, a definition member
    /// included (OW-1).
    Lock {
        node_sel: usize,
        locked: bool,
    },
    /// Edit ▸ Unlock ▸ All.
    UnlockAll,
    /// "Link identical copies": the `obj_sel`-th visible object joined to
    /// the `set_sel`-th linked placement, at the pose that lands the set's
    /// solid on it when both are the same unrotated box.
    JoinLinked {
        set_sel: usize,
        obj_sel: usize,
    },
    /// `reparent_nodes`: move the `node_sel`-th top-level node into the
    /// `group_sel`-th live group (or out to the top level when `to_top`),
    /// exercising the tree bookkeeping and its verbatim member-order
    /// restoration against every other tree op here.
    Reparent {
        node_sel: usize,
        group_sel: usize,
        to_top: bool,
    },
    /// Draw an axis-aligned lattice rectangle (0.5 m grid) on the ground
    /// sketch (the first world ground sketch, or a fresh one) inside one
    /// sketch gesture, so rectangles overlap and abut freely and the sticky
    /// rules arrange them.
    DrawRectOnGround {
        x: i32,
        y: i32,
        w: i32,
        h: i32,
    },
    /// Draw a faceted circle (a `begin_curve_with` chain carrying its exact
    /// circle) on the ground sketch inside one sketch gesture.
    DrawCircleOnGround {
        cx: i32,
        cy: i32,
        r: i32,
        segments: usize,
    },
    /// Translate one island of a world sketch by a lattice offset
    /// (`Document::transform_sketch_island`); small offsets on a coarse
    /// lattice, so it often lands on other geometry.
    MoveIsland {
        sk_sel: usize,
        isl_sel: usize,
        dx: i32,
        dy: i32,
    },
    /// Translate two islands of one world sketch together.
    MoveIslands {
        sk_sel: usize,
        a_sel: usize,
        b_sel: usize,
        dx: i32,
        dy: i32,
    },
    /// Erase one edge of a world sketch inside a sketch gesture.
    RemoveSketchEdge {
        sk_sel: usize,
        edge_sel: usize,
    },
    /// Drag a world-sketch vertex through `Document::move_sketch_vertex`;
    /// `mode` biases the target: 0 = onto another vertex, 1 = onto an
    /// edge's midpoint, 2 = a lattice offset from where it is.
    MoveSketchVertex {
        sk_sel: usize,
        v_sel: usize,
        mode: u8,
        target_sel: usize,
        dx: i32,
        dy: i32,
    },
    /// Offset one region of a world sketch inside a sketch gesture.
    OffsetRegion {
        sk_sel: usize,
        reg_sel: usize,
        dist_sel: usize,
    },
    /// Re-facet one analytic circle chain of a world sketch inside a sketch
    /// gesture.
    RefacetCurve {
        sk_sel: usize,
        curve_sel: usize,
        segments: usize,
    },
    /// Draft on the plane of the `face_sel`-th face of the `obj_sel`-th
    /// visible object (or the ground, when `ground` or nothing is visible)
    /// through the drafting engine (`Document::draft`, unified drafting §4),
    /// over every visible object with a face on that plane. The lattice
    /// (0.5 m) is anchored at the face's first outer vertex along its first
    /// edge, so shapes land on, across, and past the face's boundary,
    /// across imprints, and onto earlier drawing. `shape`: 0 rectangle,
    /// 1 faceted circle, 2 loose segment, 3 erase the `sel`-th non-boundary
    /// edge of the working sketch, 4 move the `sel`-th drawing unit of the
    /// plane (`plane_units`) by `a` lattice steps, 5 erase that unit whole.
    /// Only `DraftBoundaryEdgeTouched` is an
    /// accepted refusal (and then the document must be byte-identical);
    /// every other error fails the case.
    Draft {
        obj_sel: usize,
        face_sel: usize,
        ground: bool,
        shape: u8,
        a: (i32, i32),
        b: (i32, i32),
        sel: usize,
        segments: usize,
    },
    /// Draw a NEW detached shape (detached shapes §3.8) through
    /// `Document::draft_detached_new` on the plane [`DocOp::Draft`] would
    /// pick — the `face_sel`-th face of the `obj_sel`-th visible object, or
    /// the ground — on the same lattice: a rectangle `a` + `b`, or a circle
    /// about `a` of radius `b.0` steps. A refusal fails the case.
    DrawDetached {
        obj_sel: usize,
        face_sel: usize,
        ground: bool,
        circle: bool,
        a: (i32, i32),
        b: (i32, i32),
        segments: usize,
    },
    /// A face draft on a frozen Object (OW-1, v1.5 owner's items D1): the
    /// `face_sel`-th face of the `obj_sel`-th visible FROZEN Object, which
    /// a face draw opens detached (`Document::face_draw_detaches`), drawn
    /// there as [`DocOp::DrawDetached`] draws; the lock oracle checks the
    /// Object is untouched. While nothing visible is frozen, the
    /// `obj_sel`-th visible Object is locked first (its own undo step).
    FrozenFaceDraft {
        obj_sel: usize,
        face_sel: usize,
        circle: bool,
        a: (i32, i32),
        b: (i32, i32),
        segments: usize,
    },
    /// Edit the `sk_sel`-th detached sketch in its own context
    /// (`Document::draft_detached`): `mode` 0 moves its `sel`-th unit by
    /// `d` lattice steps in its plane, 1 erases its `sel`-th edge, 2
    /// continues drawing — a segment from its `sel`-th vertex by `d`.
    /// A refusal fails the case.
    EditDetached {
        sk_sel: usize,
        mode: u8,
        sel: usize,
        d: (i32, i32),
    },
    /// Extrude the `reg_sel`-th region of the `sk_sel`-th detached sketch
    /// (as listed by `Document::detached_sketch_units`) by `distance`.
    ExtrudeDetached {
        sk_sel: usize,
        reg_sel: usize,
        distance: f64,
    },
    Undo,
    Redo,
    /// Open a compound (a held bracket around a forwarded plugin command).
    BeginCompound,
    /// End the innermost open compound, if any.
    EndCompound,
    /// Abort the innermost open compound, if any.
    AbortCompound,
    /// A one-attribute transaction committed with coalesce key `key % 3`
    /// (2 is no key), under origin `origin % 2`.
    CoalescedAttr {
        key: u8,
        origin: u8,
        value: i64,
    },
    /// Newer data a build does not know, written into the document as a
    /// newer build would (the carry oracle, future-proof-files D29): a
    /// set, a clear, or a copy by one of the duplication paths. Applied
    /// in `run_doc_case`; `apply_doc_op` ignores it.
    Probe(carry_oracle::ProbeOp),
}

fn arb_offset() -> impl Strategy<Value = (f64, f64, f64)> {
    (-8.0..8.0f64, -8.0..8.0f64, -4.0..4.0f64)
}

/// A move of a few microns at most: two objects that met before now meet
/// a fraction of a micron off, which leaves sub-micron slivers to cut.
fn arb_micro_offset() -> impl Strategy<Value = (f64, f64, f64)> {
    (-3e-6..3e-6f64, -3e-6..3e-6f64, -3e-6..3e-6f64)
}

/// A non-degenerate rotation axis for `Transform::rotation` — it normalizes
/// internally, so only near-zero magnitude (the `DegenerateAxis` case) needs
/// filtering out.
fn arb_axis() -> impl Strategy<Value = (f64, f64, f64)> {
    (-1.0..1.0f64, -1.0..1.0f64, -1.0..1.0f64).prop_filter("degenerate axis", |&(x, y, z)| {
        x * x + y * y + z * z >= 0.01
    })
}

/// An instance placement scale: sometimes uniform (a similarity — the
/// def-owned-sketch bake in `ExplodeInstance`/`MakeUnique` succeeds),
/// sometimes per-axis (not a similarity — the bake refuses typed with
/// `CannotExplodeNonUniformScale`), so both paths are fuzz-reachable.
fn arb_scale() -> impl Strategy<Value = Vec3> {
    let comp = || 0.3..3.0f64;
    // A signed component: a negative one mirrors the pose (poses may
    // reflect; sessions and explodes bake the mirror).
    let signed = || prop_oneof![4 => comp(), 1 => comp().prop_map(|s| -s)];
    prop_oneof![
        2 => comp().prop_map(|s| Vec3::new(s, s, s)),
        3 => (comp(), comp(), comp()).prop_map(|(x, y, z)| Vec3::new(x, y, z)),
        1 => signed().prop_map(|s| Vec3::new(s, s.abs(), s.abs())),
    ]
}

/// Whether free drawing (a live sketch no object owns) lies on `plane`,
/// facing either way: a draft on the plane arranges with it, so ops that pin
/// exact counts or edges hold them only without it.
fn free_drawing_on(doc: &Document, plane: Plane) -> bool {
    let anchor = Point3::new(0.0, 0.0, 0.0)
        + plane.normal() * (-plane.signed_distance(Point3::new(0.0, 0.0, 0.0)));
    doc.sketch_ids().into_iter().any(|s| {
        doc.sketch_owner_object(s).is_none()
            && doc.sketch(s).is_some_and(|sk| {
                let q = sk.plane();
                !sk.edges().is_empty()
                    && q.normal().dot(plane.normal()).abs() > 1.0 - 1e-9
                    && q.signed_distance(anchor).abs() <= 1e-6
            })
    })
}

/// The visible objects no lock freezes: the ops that assert an edit
/// succeeds pick from these (OW-1); the rest pick from every visible
/// object, so locked operands meet their refusals.
fn editable_objects(doc: &Document) -> Vec<ObjectId> {
    doc.visible_object_ids()
        .into_iter()
        .filter(|&o| doc.node_frozen(NodeId::Object(o)).is_none())
        .collect()
}

/// A hole-free rectangular face of the `obj_sel`-th visible object (the
/// `face_sel`-th face), given two side-by-side imprints at x ∈ [0.15, 0.4]
/// and [0.6, 0.85], y ∈ [0.25, 0.75] of its frame — returned as
/// `(origin corner, full u extent, full v extent)`, counter-clockwise seen
/// from the face. `None` (nothing changed) when the face is not a hole-free
/// rectangle.
fn two_imprints(
    doc: &mut Document,
    obj_sel: usize,
    face_sel: usize,
    step: usize,
) -> Option<(ObjectId, (Point3, Vec3, Vec3))> {
    let oid = nth(&editable_objects(doc), obj_sel)?;
    let obj = doc.object(oid).expect("visible id resolves");
    let face = obj.faces().keys().nth(face_sel % obj.faces().len())?;
    if !obj.faces()[face].inner_loops.is_empty() {
        return None;
    }
    let ring: Vec<Point3> = obj.loop_positions(obj.faces()[face].outer_loop).collect();
    let rectangle = ring.len() == 4
        && (0..4).all(|i| {
            let e0 = ring[(i + 1) % 4] - ring[i];
            let e1 = ring[(i + 2) % 4] - ring[(i + 1) % 4];
            e0.length() >= 1e-3 && e0.dot(e1).abs() <= 1e-9 * e0.length() * e1.length()
        });
    if !rectangle {
        return None;
    }
    let frame = (ring[0], ring[1] - ring[0], ring[3] - ring[0]);
    let at = |x: f64, y: f64| frame.0 + frame.1 * x + frame.2 * y;
    for (x0, x1) in [(0.15, 0.4), (0.6, 0.85)] {
        let obj = doc.object(oid).expect("visible id resolves");
        let holder = obj
            .faces()
            .keys()
            .find(|&f| obj.face_contains_point(f, at(0.05, 0.05)))
            .expect("the rectangle again");
        let imprinted = doc.apply_object_op(
            oid,
            KernelOp::SplitFaceInner {
                face: holder,
                loop_path: vec![at(x0, 0.25), at(x1, 0.25), at(x1, 0.75), at(x0, 0.75)],
                restore: None,
                curves: Vec::new(),
                edge_attrs: Vec::new(),
            },
        );
        assert!(
            imprinted.is_ok(),
            "step {step}: an imprint on a fresh rectangle was refused: {:?}",
            imprinted.err()
        );
    }
    Some((oid, frame))
}

/// The world-sketch edit ops (ground drawing, island/vertex moves, erase,
/// offset, re-facet), weighted among themselves.
fn arb_sketch_edit() -> impl Strategy<Value = DocOp> {
    prop_oneof![
        3 => (0..16i32, 0..16i32, 1..8i32, 1..8i32)
            .prop_map(|(x, y, w, h)| DocOp::DrawRectOnGround { x, y, w, h }),
        1 => (0..16i32, 0..16i32, 1..8i32, 24..40usize)
            .prop_map(|(cx, cy, r, segments)| DocOp::DrawCircleOnGround { cx, cy, r, segments }),
        3 => (any::<usize>(), any::<usize>(), -6..=6i32, -6..=6i32)
            .prop_map(|(sk_sel, isl_sel, dx, dy)| DocOp::MoveIsland { sk_sel, isl_sel, dx, dy }),
        2 => (any::<usize>(), any::<usize>(), any::<usize>(), -6..=6i32, -6..=6i32)
            .prop_map(|(sk_sel, a_sel, b_sel, dx, dy)| DocOp::MoveIslands {
                sk_sel, a_sel, b_sel, dx, dy,
            }),
        1 => (any::<usize>(), any::<usize>())
            .prop_map(|(sk_sel, edge_sel)| DocOp::RemoveSketchEdge { sk_sel, edge_sel }),
        3 => (any::<usize>(), any::<usize>(), 0..3u8, any::<usize>(), -6..=6i32, -6..=6i32)
            .prop_map(|(sk_sel, v_sel, mode, target_sel, dx, dy)| DocOp::MoveSketchVertex {
                sk_sel, v_sel, mode, target_sel, dx, dy,
            }),
        1 => (any::<usize>(), any::<usize>(), any::<usize>())
            .prop_map(|(sk_sel, reg_sel, dist_sel)| DocOp::OffsetRegion { sk_sel, reg_sel, dist_sel }),
        1 => (any::<usize>(), any::<usize>(), 24..64usize)
            .prop_map(|(sk_sel, curve_sel, segments)| DocOp::RefacetCurve {
                sk_sel, curve_sel, segments,
            }),
        6 => (
            any::<usize>(),
            any::<usize>(),
            proptest::bool::weighted(0.15),
            0..6u8,
            (-2..14i32, -2..14i32),
            (1..9i32, 1..9i32),
            any::<usize>(),
            24..40usize,
        )
            .prop_map(|(obj_sel, face_sel, ground, shape, a, b, sel, segments)| {
                DocOp::Draft { obj_sel, face_sel, ground, shape, a, b, sel, segments }
            }),
        2 => (
            any::<usize>(),
            any::<usize>(),
            proptest::bool::weighted(0.25),
            any::<bool>(),
            (-2..14i32, -2..14i32),
            (1..9i32, 1..9i32),
            24..40usize,
        )
            .prop_map(|(obj_sel, face_sel, ground, circle, a, b, segments)| {
                DocOp::DrawDetached { obj_sel, face_sel, ground, circle, a, b, segments }
            }),
        1 => (
            any::<usize>(),
            any::<usize>(),
            any::<bool>(),
            (-2..14i32, -2..14i32),
            (1..9i32, 1..9i32),
            24..40usize,
        )
            .prop_map(|(obj_sel, face_sel, circle, a, b, segments)| {
                DocOp::FrozenFaceDraft { obj_sel, face_sel, circle, a, b, segments }
            }),
        2 => (any::<usize>(), 0..3u8, any::<usize>(), (-6..=6i32, -6..=6i32))
            .prop_map(|(sk_sel, mode, sel, d)| DocOp::EditDetached { sk_sel, mode, sel, d }),
        1 => (
            any::<usize>(),
            any::<usize>(),
            (-3.0..3.0f64).prop_filter("degenerate distance", |d| d.abs() >= 0.05),
        )
            .prop_map(|(sk_sel, reg_sel, distance)| DocOp::ExtrudeDetached {
                sk_sel, reg_sel, distance,
            }),
    ]
}

/// World-sketch edits with undo/redo interleaved, for the sketch-focused
/// property.
fn arb_world_sketch_op() -> impl Strategy<Value = DocOp> {
    prop_oneof![
        12 => arb_sketch_edit(),
        3 => Just(DocOp::Undo),
        2 => Just(DocOp::Redo),
    ]
}

/// A campaign knob: `FUZZ_FOLLOW_BOOST=<n>` multiplies the weights of the
/// Follow Me and extrude-as-new ops (read once; unset or invalid is 1, which
/// leaves the strategy exactly as written).
fn follow_boost() -> u32 {
    static BOOST: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *BOOST.get_or_init(|| {
        std::env::var("FUZZ_FOLLOW_BOOST")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|&n| n >= 1)
            .map_or(1, |n: u32| n.min(1000))
    })
}

fn arb_doc_op() -> impl Strategy<Value = DocOp> {
    let distance = || (-4.0..4.0f64).prop_filter("degenerate distance", |d| d.abs() >= 0.05);
    prop_oneof![
        3 => (any::<usize>(), any::<usize>(), distance()).prop_map(|(obj_sel, face_sel, distance)| {
            DocOp::PushPull { obj_sel, face_sel, distance }
        }),
        2 => (any::<usize>(), any::<usize>(), any::<usize>(), any::<usize>(), 0.25..0.75f64, 0.25..0.75f64)
            .prop_map(|(obj_sel, face_sel, edge_a, edge_b, ta, tb)| DocOp::SplitFace {
                obj_sel, face_sel, edge_a, edge_b, ta, tb,
            }),
        2 => (any::<usize>(), any::<usize>(), 0.3..0.7f64, proptest::bool::ANY).prop_map(
            |(obj_sel, face_sel, shrink, staple)| {
                DocOp::SplitFaceInner { obj_sel, face_sel, shrink, staple }
            }
        ),
        2 => (
            any::<usize>(),
            any::<usize>(),
            [any::<usize>(), any::<usize>(), any::<usize>()],
            [0.2..0.8f64, 0.2..0.8f64, 0.2..0.8f64],
            proptest::bool::ANY,
        )
            .prop_map(|(obj_sel, face_sel, edges, ts, pull_in)| DocOp::ImprintTouchingLoop {
                obj_sel, face_sel, edges, ts, pull_in,
            }),
        2 => (
            any::<usize>(),
            any::<usize>(),
            any::<usize>(),
            0.2..0.8f64,
            0.2..1.0f64,
            proptest::bool::ANY,
        )
            .prop_map(|(obj_sel, face_sel, side, t, frac, twin)| DocOp::TangentCircle {
                obj_sel, face_sel, side, t, frac, twin,
            }),
        2 => (
            any::<usize>(),
            any::<usize>(),
            any::<usize>(),
            (0.0..1.0f64, 0.0..1.0f64),
            0.1..1.0f64,
            proptest::bool::ANY,
        )
            .prop_map(|(obj_sel, face_sel, side, ts, frac, merge_back)| DocOp::HoleChord {
                obj_sel, face_sel, side, ts, frac, merge_back,
            }),
        2 => (
            any::<usize>(),
            any::<usize>(),
            any::<usize>(),
            (0.0..1.0f64, 0.0..1.0f64),
            0.1..1.0f64,
            proptest::bool::ANY,
            proptest::bool::ANY,
        )
            .prop_map(|(obj_sel, face_sel, side, ts, frac, circle, from_inside)| {
                DocOp::CrossingLoop { obj_sel, face_sel, side, ts, frac, circle, from_inside }
            }),
        2 => (
            any::<usize>(),
            any::<usize>(),
            (0.0..1.0f64, 0.0..1.0f64),
            0.0..1.0f64,
            proptest::bool::ANY,
        )
            .prop_map(|(obj_sel, face_sel, ts, frac, circle)| DocOp::BridgeLoop {
                obj_sel, face_sel, ts, frac, circle,
            }),
        2 => (any::<usize>(), any::<usize>(), (0.0..1.0f64, 0.0..1.0f64), proptest::bool::ANY)
            .prop_map(|(obj_sel, face_sel, ts, top)| DocOp::MultiRunMerge {
                obj_sel, face_sel, ts, top,
            }),
        2 => (any::<usize>(), any::<usize>(), proptest::bool::ANY).prop_map(
            |(obj_sel, edge_sel, from_features)| DocOp::MergeCoplanar {
                obj_sel, edge_sel, from_features,
            }
        ),
        3 => (0u8..3, any::<usize>(), any::<usize>()).prop_map(|(kind, a_sel, b_sel)| {
            DocOp::Boolean { kind, a_sel, b_sel }
        }),
        2 => (any::<usize>(), arb_offset()).prop_map(|(obj_sel, offset)| {
            DocOp::Translate { obj_sel, offset }
        }),
        2 => (any::<usize>(), arb_offset()).prop_map(|(obj_sel, offset)| {
            DocOp::Duplicate { obj_sel, offset }
        }),
        1 => (any::<usize>(), arb_offset()).prop_map(|(obj_sel, offset)| {
            DocOp::DuplicateLinked { obj_sel, offset }
        }),
        2 => (any::<usize>(), (0.2..3.0f64, 0.2..3.0f64, 0.2..3.0f64)).prop_map(
            |(obj_sel, factors)| DocOp::NonUniformScale { obj_sel, factors }
        ),
        // KB-25: micron-scale moves and deep shrinks, so booleans, structure
        // ops and undo meet faces under the old 1e-12 m² area floor (kept
        // now when at least 10 nm wide), with the reopen check every step.
        1 => (any::<usize>(), arb_micro_offset()).prop_map(|(obj_sel, offset)| {
            DocOp::Translate { obj_sel, offset }
        }),
        1 => (any::<usize>(), (1e-7..1e-5f64, 1e-7..1e-5f64, 1e-7..1e-5f64)).prop_map(
            |(obj_sel, factors)| DocOp::NonUniformScale { obj_sel, factors }
        ),
        // A reflection baked into a visible object (negative x factor).
        1 => (any::<usize>(), (0.2..3.0f64, 0.2..3.0f64, 0.2..3.0f64)).prop_map(
            |(obj_sel, f)| DocOp::NonUniformScale { obj_sel, factors: (-f.0, f.1, f.2) }
        ),
        2 => (any::<usize>(), 0.5..2.0f64).prop_map(
            |(obj_sel, scale)| DocOp::Reshape { obj_sel, scale }
        ),
        2 => (any::<usize>(), any::<usize>(), 0.05..1.0f64, any::<bool>()).prop_map(
            |(obj_sel, pick, radius_frac, logical)| DocOp::Blend { obj_sel, pick, radius_frac, logical }
        ),
        2 => (any::<usize>(), blend_ops::arb_uneven_chamfer()).prop_map(
            |(obj_sel, chamfer)| DocOp::ChamferUneven { obj_sel, chamfer }
        ),
        1 => (any::<usize>(), any::<usize>(), 0.3..1.5f64, 0.3..0.9f64, any::<bool>()).prop_map(
            |(obj_sel, pick, factor, ratio, flip)| DocOp::ResizeUneven {
                obj_sel, pick, factor, ratio, flip,
            }
        ),
        1 => (any::<usize>(), any::<usize>()).prop_map(
            |(obj_sel, pick)| DocOp::RemoveBlend { obj_sel, pick }
        ),
        1 => (any::<usize>(), any::<usize>(), 0.3..1.5f64).prop_map(
            |(obj_sel, pick, factor)| DocOp::ResizeBlend { obj_sel, pick, factor }
        ),
        2 => (any::<usize>(), 0u8..3, 0.05..1.0f64).prop_map(
            |(obj_sel, mode, amount_frac)| DocOp::Deform { obj_sel, mode, amount_frac }
        ),
        4 => (any::<usize>(), any::<usize>(), 0.0..std::f64::consts::TAU).prop_map(
            |(obj_sel, face_sel, turn)| DocOp::OwnSketch { obj_sel, face_sel, turn }
        ),
        1 => any::<usize>().prop_map(|node_sel| DocOp::Delete { node_sel }),
        1 => (2usize..4).prop_map(|count| DocOp::Group { count }),
        1 => any::<usize>().prop_map(|group_sel| DocOp::Ungroup { group_sel }),
        1 => any::<usize>().prop_map(|node_sel| DocOp::MakeComponent { node_sel }),
        1 => (any::<usize>(), arb_axis(), -3.0..3.0f64, arb_scale(), arb_offset()).prop_map(
            |(comp_sel, axis, angle, scale, offset)| DocOp::PlaceInstance {
                comp_sel, axis, angle, scale, offset,
            }
        ),
        1 => any::<usize>().prop_map(|inst_sel| DocOp::ExplodeInstance { inst_sel }),
        1 => (any::<usize>(), any::<usize>(), any::<usize>(), distance()).prop_map(
            |(comp_sel, member_sel, face_sel, distance)| DocOp::DefOp {
                comp_sel, member_sel, face_sel, distance,
            }
        ),
        1 => (any::<usize>(), distance()).prop_map(|(inst_sel, distance)| {
            DocOp::DrawAndExtrudeInInstance { inst_sel, distance }
        }),
        1 => any::<usize>().prop_map(|inst_sel| DocOp::DrawInInstance { inst_sel }),
        1 => (any::<usize>(), any::<usize>()).prop_map(|(comp_sel, member_sel)| {
            DocOp::DeleteDefMember { comp_sel, member_sel }
        }),
        1 => any::<usize>().prop_map(|inst_sel| DocOp::MakeUnique { inst_sel }),
        1 => (arb_offset(), arb_axis()).prop_map(|(origin, direction)| {
            DocOp::AddGuideLine { origin, direction }
        }),
        1 => (any::<usize>(), arb_axis(), -3.0..3.0f64, arb_offset()).prop_map(
            |(guide_sel, axis, angle, offset)| DocOp::MoveGuide {
                guide_sel, axis, angle, offset,
            }
        ),
        1 => (any::<usize>(), arb_offset(), 1u32..4).prop_map(|(guide_sel, offset, count)| {
            DocOp::CopyGuide { guide_sel, offset, count }
        }),
        1 => (0u8..3, any::<usize>(), any::<usize>(), any::<usize>()).prop_map(
            |(kind, comp_sel, a_sel, b_sel)| DocOp::BooleanInComponent {
                comp_sel, kind, a_sel, b_sel,
            }
        ),
        1 => (any::<usize>(), any::<usize>(), arb_offset(), arb_axis()).prop_map(
            |(inst_sel, member_sel, origin, direction)| DocOp::SliceDefMember {
                inst_sel, member_sel, origin, direction,
            }
        ),
        1 => (any::<usize>(), any::<usize>(), arb_axis(), -3.0..3.0f64, arb_scale(), arb_offset())
            .prop_map(|(inst_sel, member_sel, axis, angle, scale, offset)| {
                DocOp::TransformDefMember { inst_sel, member_sel, axis, angle, scale, offset }
            }),
        1 => (any::<usize>(), any::<usize>(), any::<usize>(), proptest::option::of(distance()))
            .prop_map(|(inst_sel, member_sel, face_sel, stop_len)| {
                DocOp::FollowMeAroundMemberFaceInInstance { inst_sel, member_sel, face_sel, stop_len }
            }),
        2 => (-20.0..20.0f64, -20.0..20.0f64, distance()).prop_map(|(x, y, depth)| {
            DocOp::PlaceText { x, y, depth: depth.abs() }
        }),
        1 => (0.2..5.0f64).prop_map(|factor| DocOp::Rescale { factor }),
        1 => (any::<usize>(), arb_offset(), arb_axis(), 0.0..std::f64::consts::TAU).prop_map(
            |(comp_sel, origin, axis, angle)| DocOp::RebaseDefinition { comp_sel, origin, axis, angle }
        ),
        1 => (any::<usize>(), 0u8..3).prop_map(|(inst_sel, axis)| DocOp::FlipInstance { inst_sel, axis }),
        1 => (arb_offset(), arb_offset(), 0.0..std::f64::consts::TAU).prop_map(
            |(origin, axis, angle)| DocOp::SetAxes { origin, axis, angle }
        ),
        2 => (any::<usize>(), any::<usize>(), any::<usize>(), arb_offset()).prop_map(
            |(obj_sel, v_a, v_b, offset)| DocOp::AddLinearDimension { obj_sel, v_a, v_b, offset }
        ),
        2 => (any::<usize>(), any::<usize>(), 0.1..5.0f64, arb_offset()).prop_map(
            |(obj_sel, v_sel, radius, leader)| DocOp::AddRadialDimension {
                obj_sel, v_sel, radius, leader,
            }
        ),
        1 => arb_offset().prop_map(|p| DocOp::AddLeaderText { p }),
        1 => any::<usize>().prop_map(|ann_sel| DocOp::DeleteAnnotation { ann_sel }),
        1 => (any::<usize>(), "[a-z]{0,6}").prop_map(|(ann_sel, text)| {
            DocOp::UpdateAnnotationText { ann_sel, text }
        }),
        2 => (any::<usize>(), any::<usize>(), any::<usize>()).prop_map(
            |(obj_sel, face_sel, mat_sel)| DocOp::PaintFace { obj_sel, face_sel, mat_sel }
        ),
        1 => (any::<usize>(), any::<usize>()).prop_map(|(obj_sel, mat_sel)| {
            DocOp::SetObjectMaterial { obj_sel, mat_sel }
        }),
        2 => (proptest::bool::ANY, any::<usize>(), any::<usize>(), any::<usize>()).prop_map(
            |(object_scope, obj_sel, from_sel, to_sel)| DocOp::ReplaceMaterial {
                object_scope, obj_sel, from_sel, to_sel,
            }
        ),
        1 => (any::<usize>(), any::<usize>(), any::<usize>()).prop_map(
            |(obj_sel, face_sel, frame_sel)| DocOp::SetFaceUvFrame { obj_sel, face_sel, frame_sel }
        ),
        2 => (any::<usize>(), any::<usize>(), proptest::bool::ANY, any::<usize>()).prop_map(
            |(obj_sel, elem_sel, edge, op_sel)| DocOp::ElementAttr { obj_sel, elem_sel, edge, op_sel }
        ),
        1 => (any::<usize>(), "[A-Za-z]{1,8}").prop_map(|(mat_sel, name)| {
            DocOp::RenameMaterial { mat_sel, name }
        }),
        1 => any::<usize>().prop_map(|mat_sel| DocOp::DeleteMaterial { mat_sel }),
        1 => any::<usize>().prop_map(|comp_sel| DocOp::DeleteDefinition { comp_sel }),
        1 => Just(DocOp::PurgeUnused),
        3 => (any::<usize>(), proptest::bool::ANY)
            .prop_map(|(node_sel, locked)| DocOp::Lock { node_sel, locked }),
        1 => Just(DocOp::UnlockAll),
        1 => (any::<usize>(), any::<usize>())
            .prop_map(|(set_sel, obj_sel)| DocOp::JoinLinked { set_sel, obj_sel }),
        1 => (any::<usize>(), any::<usize>(), proptest::bool::ANY).prop_map(
            |(node_sel, group_sel, to_top)| DocOp::Reparent { node_sel, group_sel, to_top }
        ),
        14 => arb_sketch_edit(),
        2 => Just(DocOp::Undo),
        1 => Just(DocOp::Redo),
        1 => Just(DocOp::BeginCompound),
        1 => Just(DocOp::EndCompound),
        1 => Just(DocOp::AbortCompound),
        2 => (0..3u8, 0..2u8, -50..50i64)
            .prop_map(|(key, origin, value)| DocOp::CoalescedAttr { key, origin, value }),
        3 => carry_oracle::arb_probe_op().prop_map(DocOp::Probe),
        2 * follow_boost() => arb_follow_along_sketch(),
        2 * follow_boost() => arb_follow_around_face(),
        2 * follow_boost() => arb_follow_from_face(),
        follow_boost() => (
            proptest::option::weighted(0.25, any::<usize>()),
            arb_pose(),
            any::<usize>(),
            any::<usize>(),
            distance(),
        )
            .prop_map(|(inst, pose, obj_sel, face_sel, distance)| DocOp::ExtrudeFaceAsNew {
                inst, pose, obj_sel, face_sel, distance,
            }),
    ]
}

/// What a compound began on: both history depths and the state hash. A
/// rollback (an abort, or a refused end) restores the whole snapshot taken
/// at begin, both stacks included, so all three come back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BeginRecord {
    undo_depth: usize,
    redo_depth: usize,
    state_hash: u64,
}

impl BeginRecord {
    fn of(doc: &Document) -> Self {
        Self {
            undo_depth: doc.undo_depth(),
            redo_depth: doc.redo_depth(),
            state_hash: doc.state_hash(),
        }
    }
}

/// One open compound in `run_doc_case`: its token, what it began on, and
/// whether a commit landed inside it.
struct OpenCompound {
    token: kernel::CompoundToken,
    begin: BeginRecord,
    wrote: bool,
}

/// A rollback restores exactly what the compound began on: undo depth,
/// redo depth and state hash, each checked on its own.
fn check_rolled_back_to(
    doc: &Document,
    begin: &BeginRecord,
    step: usize,
    what: &str,
) -> Result<(), TestCaseError> {
    prop_assert_eq!(
        doc.undo_depth(),
        begin.undo_depth,
        "step {}: {} restores its undo history",
        step,
        what
    );
    prop_assert_eq!(
        doc.redo_depth(),
        begin.redo_depth,
        "step {}: {} restores its redo history",
        step,
        what
    );
    prop_assert_eq!(
        doc.state_hash(),
        begin.state_hash,
        "step {}: {} restores its begin state",
        step,
        what
    );
    Ok(())
}

/// The refusals `end_compound` makes after restoring the begin snapshot
/// (`bracket_disturbance`): an undo ran inside, the session stack or a
/// sketch gesture is unbalanced. Each is an abort.
fn is_end_refusal(e: &kernel::DocumentError) -> bool {
    matches!(
        e,
        kernel::DocumentError::TransactionHistoryDisturbed
            | kernel::DocumentError::TransactionSessionUnbalanced
            | kernel::DocumentError::TransactionGestureUnbalanced
    )
}

thread_local! {
    /// Steps of the current thread's case that rolled back to a compound's
    /// begin, so a pinned case can assert its rollback really happened.
    static ROLLBACKS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A fraction of the path's length to stop a partial sweep at, sometimes.
fn arb_stop() -> impl Strategy<Value = Option<f64>> {
    proptest::option::weighted(0.3, 0.1..1.0f64)
}

/// A pose for an instance made on demand: the strategy `PlaceInstance`
/// uses (any rotation, reflections and non-uniform scales included).
fn arb_pose() -> impl Strategy<Value = PoseSeed> {
    (arb_axis(), -3.0..3.0f64, arb_scale(), arb_offset()).prop_map(
        |(axis, angle, scale, offset)| PoseSeed {
            axis,
            angle,
            scale,
            offset,
        },
    )
}

fn arb_follow_along_sketch() -> impl Strategy<Value = DocOp> {
    (
        (
            proptest::option::weighted(0.25, any::<usize>()),
            arb_pose(),
            any::<u8>(),
            (-6..6i32, -6..6i32),
            any::<u8>(),
            [any::<u8>(), any::<u8>(), any::<u8>()],
            [any::<u8>(), any::<u8>()],
            any::<usize>(),
            0.2..0.8f64,
        ),
        (
            (0.1..0.6f64, -0.9..0.9f64, -0.9..0.9f64),
            proptest::bool::weighted(0.5),
            any::<u8>(),
            arb_stop(),
            -1.5..1.5f64,
            0.5..1.5f64,
            any::<usize>(),
        ),
        (
            prop_oneof![8 => Just(0u8), 1 => 1u8..4],
            prop_oneof![6 => Just(0.0f64), 1 => 0.1..0.6f64],
            prop_oneof![8 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8)],
            any::<u8>(),
            prop_oneof![14 => Just(0u8), 1 => Just(1u8), 1 => Just(2u8), 1 => Just(3u8)],
        ),
    )
        .prop_map(
            |(
                (inst, pose, shape, start, heading, lens, turns, segs, t),
                (prof, attach, entry, stop, twist, end_scale, group_sel),
                (tilt, skew, pshape, lathe, bad),
            )| DocOp::FollowAlongSketch {
                inst,
                pose,
                shape,
                start,
                heading,
                lens,
                turns,
                segs,
                t,
                prof,
                attach,
                entry,
                stop,
                twist,
                end_scale,
                group_sel,
                tilt,
                skew,
                pshape,
                lathe,
                bad,
            },
        )
}

fn arb_follow_around_face() -> impl Strategy<Value = DocOp> {
    (
        proptest::option::weighted(0.25, any::<usize>()),
        arb_pose(),
        any::<usize>(),
        any::<usize>(),
        any::<usize>(),
        0.2..0.8f64,
        (-0.4..0.4f64, -0.4..0.4f64, 0.1..0.5f64, 0.1..0.5f64),
        any::<u8>(),
        arb_stop(),
    )
        .prop_map(
            |(inst, pose, obj_sel, face_sel, edge_sel, t, prof, entry, stop)| {
                DocOp::FollowAroundFace {
                    inst,
                    pose,
                    obj_sel,
                    face_sel,
                    edge_sel,
                    t,
                    prof,
                    entry,
                    stop,
                }
            },
        )
}

fn arb_follow_from_face() -> impl Strategy<Value = DocOp> {
    (
        (
            proptest::option::weighted(0.25, any::<usize>()),
            arb_pose(),
            any::<usize>(),
            any::<usize>(),
            proptest::option::weighted(
                0.4,
                (
                    any::<usize>(),
                    any::<usize>(),
                    proptest::bool::weighted(0.7),
                ),
            ),
            proptest::bool::ANY,
            (0.5..3.0f64, 0.5..2.0f64),
            proptest::bool::ANY,
        ),
        (any::<u8>(), arb_stop(), -1.5..1.5f64, 0.5..1.5f64),
    )
        .prop_map(
            |(
                (inst, pose, obj_sel, face_sel, path_face, back, len, turn),
                (entry, stop, twist, end_scale),
            )| DocOp::FollowFromFace {
                inst,
                pose,
                obj_sel,
                face_sel,
                path_face,
                back,
                len,
                turn,
                entry,
                stop,
                twist,
                end_scale,
            },
        )
}

/// The compound and coalescing ops, applied in `run_doc_case` (they need
/// the stack of open compounds). `Ok(true)` when `op` was one of them.
/// `rolled_back` is set when the document went back to a compound's begin,
/// by an `AbortCompound` or a refused `EndCompound` (any refusal of
/// `is_end_refusal`): that step moves
/// between accepted states, as undo does, rather than forward, so the
/// per-step oracles that compare against the pre-step state skip it. In
/// their place the op checks both history depths and the state hash are
/// those the compound began on (`check_rolled_back_to`).
fn apply_compound_op(
    doc: &mut Document,
    step: usize,
    op: &DocOp,
    open: &mut Vec<OpenCompound>,
    rolled_back: &mut bool,
) -> Result<bool, TestCaseError> {
    let meta = |label: &str, origin: u8, coalesce: Option<String>| kernel::CompoundMeta {
        label: label.to_string(),
        origin: kernel::HistoryOrigin::Connection(format!("plugin:fuzz.p{origin}")),
        coalesce,
    };
    match op {
        DocOp::BeginCompound => {
            let begin = BeginRecord::of(doc);
            open.push(OpenCompound {
                token: doc.begin_compound(meta("compound", 0, None)),
                begin,
                wrote: false,
            });
        }
        DocOp::EndCompound => {
            if let Some(OpenCompound {
                token,
                begin,
                wrote,
            }) = open.pop()
            {
                match doc.end_compound(token) {
                    // Everything the compound held is one entry on top of
                    // the history it began on: nothing leaked below it
                    // (a coalesced commit, say).
                    Ok(outcome) => {
                        prop_assert_eq!(
                            doc.undo_depth(),
                            begin.undo_depth + usize::from(outcome.committed),
                            "step {}: a compound's work is one entry above its start",
                            step
                        );
                        prop_assert!(
                            !wrote || outcome.committed,
                            "step {}: a coalesced commit inside escaped the compound",
                            step
                        );
                        if outcome.committed
                            && let Some(outer) = open.last_mut()
                        {
                            outer.wrote = true;
                        }
                    }
                    // An undo inside, or a session or gesture left
                    // unbalanced, disturbs the compound: refused and
                    // restored to exactly what it began on, which is the
                    // contract. Anything done inside, a lock included, is
                    // gone with it.
                    Err(e) if is_end_refusal(&e) => {
                        check_rolled_back_to(doc, &begin, step, "a refused compound end")?;
                        *rolled_back = true;
                        ROLLBACKS.with(|r| r.set(r.get() + 1));
                    }
                    Err(e) => {
                        return Err(TestCaseError::fail(format!(
                            "step {step}: end_compound failed: {e}"
                        )));
                    }
                }
            }
        }
        DocOp::AbortCompound => {
            if let Some(OpenCompound { token, begin, .. }) = open.pop() {
                let before = doc.document_epoch();
                doc.abort_compound(token).map_err(|e| {
                    TestCaseError::fail(format!("step {step}: abort_compound failed: {e}"))
                })?;
                prop_assert!(doc.document_epoch() > before, "abort moves the epoch");
                check_rolled_back_to(doc, &begin, step, "an abort")?;
                *rolled_back = true;
                ROLLBACKS.with(|r| r.set(r.get() + 1));
            }
        }
        DocOp::CoalescedAttr { key, origin, value } => {
            let txn = doc.begin_transaction();
            doc.attr_set(
                kernel::AttrTarget::Document,
                "org.fuzz",
                "k",
                kernel::AttrValue::Int(*value),
            )
            .map_err(|e| TestCaseError::fail(format!("step {step}: attr_set failed: {e}")))?;
            let coalesce = (*key < 2).then(|| format!("k{key}"));
            doc.commit_transaction(txn, meta("edit", *origin, coalesce))
                .map_err(|e| TestCaseError::fail(format!("step {step}: commit failed: {e}")))?;
            if let Some(top) = open.last_mut() {
                top.wrote = true;
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Fixed 3-material palette, seeded once. `add_material` is deliberately
/// not on the undo stack, and `delete_material` tombstones rather than
/// removes, so these handles stay VALID for the whole test — a deleted one
/// simply refuses typed (`UnknownMaterial`) until an undo revives it,
/// which is exactly the stale-handle path worth fuzzing. `mat_sel % 4`
/// resolves into it: `3` (the last slot) is the unpainted sentinel `None`.
fn seed_materials(doc: &mut Document) -> Vec<MaterialId> {
    vec![
        doc.add_material(Material::solid("Red", Rgba8::rgb(220, 30, 30))),
        doc.add_material(Material::solid("Green", Rgba8::rgb(30, 220, 30))),
        doc.add_material(Material::solid("Blue", Rgba8::rgb(30, 30, 220))),
    ]
}

/// Resolves a fuzz `mat_sel` against the fixed palette: `sel % (len + 1)`,
/// the last index being the unpainted sentinel `None`.
fn pick_material(materials: &[MaterialId], sel: usize) -> Option<MaterialId> {
    let idx = sel % (materials.len() + 1);
    materials.get(idx).copied()
}

/// Resolves a fuzz `frame_sel` against a small fixed set of sample
/// [`UvFrame`]s, `sel % 6` — three well-formed frames, two deliberately
/// DEGENERATE ones (a zero-length gradient, and parallel `s`/`t`) that
/// `set_face_uv_frame` must refuse ([`DocumentError::DegenerateUvFrame`])
/// rather than silently store — `apply_doc_op` below discards the
/// `Result` via `let _ =`, same posture as `PaintFace`, so the refusal
/// itself isn't asserted here; `check_doc`'s invariant walk after every
/// step is what proves the refusal left the document uncorrupted — and
/// the last index `None` (the planar-default sentinel), same modulo
/// convention as `pick_material`.
fn pick_uv_frame(sel: usize) -> Option<UvFrame> {
    const FRAMES: [UvFrame; 5] = [
        UvFrame {
            s: Vec3 {
                x: 1.0,
                y: 0.0,
                z: 0.0,
            },
            t: Vec3 {
                x: 0.0,
                y: 1.0,
                z: 0.0,
            },
            u0: 0.0,
            v0: 0.0,
        },
        UvFrame {
            s: Vec3 {
                x: 0.0,
                y: 2.0,
                z: 0.0,
            },
            t: Vec3 {
                x: -2.0,
                y: 0.0,
                z: 0.0,
            },
            u0: 0.25,
            v0: -0.5,
        },
        UvFrame {
            s: Vec3 {
                x: 0.5,
                y: 0.5,
                z: 0.0,
            },
            t: Vec3 {
                x: -0.5,
                y: 0.5,
                z: 0.7,
            },
            u0: 1.0,
            v0: 1.0,
        },
        // Degenerate: zero-length s gradient.
        UvFrame {
            s: Vec3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            t: Vec3 {
                x: 1.0,
                y: 0.0,
                z: 0.0,
            },
            u0: 0.0,
            v0: 0.0,
        },
        // Degenerate: s and t parallel (no genuine 2D gradient).
        UvFrame {
            s: Vec3 {
                x: 1.0,
                y: 0.0,
                z: 0.0,
            },
            t: Vec3 {
                x: 2.0,
                y: 0.0,
                z: 0.0,
            },
            u0: 0.0,
            v0: 0.0,
        },
    ];
    let idx = sel % (FRAMES.len() + 1);
    FRAMES.get(idx).copied()
}

/// One object's material state in a [`MaterialsSnapshot`]: its base, plus
/// every face's own (sorted by handle).
type ObjectMaterialsSnapshot = (
    ObjectId,
    Option<MaterialId>,
    Vec<(FaceId, Option<MaterialId>)>,
);

/// Every visible object's material state: base material, plus every face's
/// own — for the LOCAL round-trip check bracketing a single
/// `replace_material` call (see `DocOp::ReplaceMaterial` in `apply_doc_op`).
/// Raw handles are fine here (unlike `doc_fingerprint`, which must survive a
/// full document reload/replay): this snapshot only ever compares against
/// another snapshot of the SAME live `Document`, taken immediately before
/// and after one `replace_material` + its own immediate undo/redo — it never
/// crosses an earlier structural op's own undo/redo, so it can't land on the
/// face-handle-drift gap `doc_fingerprint`'s doc comment describes.
type MaterialsSnapshot = Vec<ObjectMaterialsSnapshot>;

fn snapshot_materials(doc: &Document) -> MaterialsSnapshot {
    let mut objects: Vec<_> = doc
        .visible_object_ids()
        .into_iter()
        .map(|oid| {
            let obj = doc.object(oid).expect("visible id resolves");
            let mut faces: Vec<(FaceId, Option<MaterialId>)> = obj
                .faces()
                .iter()
                .map(|(fid, f)| (fid, f.material))
                .collect();
            faces.sort_unstable_by_key(|&(fid, _)| fid);
            (oid, obj.default_material(), faces)
        })
        .collect();
    objects.sort_unstable_by_key(|&(oid, _, _)| oid);
    objects
}

/// Seeds one box by sketching a rectangle on the ground plane and extruding.
/// Overlapping seed rectangles extrude directly — the standing-solid gate was
/// dropped, so interpenetration is allowed everywhere (the sketch-solid-model design).
fn add_box(doc: &mut Document, x: f64, y: f64, dx: f64, dy: f64, h: f64) -> ObjectId {
    let plane = Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("unit normal");
    let s = doc.add_sketch(plane);
    doc.begin_sketch_gesture(s).expect("gesture opens");
    {
        let sk = doc.sketch_mut(s).expect("sketch exists");
        let p = [
            Point3::new(x, y, 0.0),
            Point3::new(x + dx, y, 0.0),
            Point3::new(x + dx, y + dy, 0.0),
            Point3::new(x, y + dy, 0.0),
        ];
        for k in 0..4 {
            sk.add_segment(p[k], p[(k + 1) % 4]).expect("segment adds");
        }
    }
    doc.end_sketch_gesture(s).expect("gesture closes");
    let region = doc
        .sketch(s)
        .expect("sketch exists")
        .regions()
        .keys()
        .next()
        .expect("rectangle closes one region");
    let (oid, _) = doc.extrude_region(s, region, h).expect("box extrudes");
    oid
}

/// The tolerated undo/redo gaps surfacing through the document layer:
/// - the `UnbuildPushPull` inverse refusing typed when its recorded walls are
///   no longer pristine quads (see `op_fuzz.rs::is_known_inverse_guard_gap`
///   for the full rationale). The two op-level gaps this once also
///   tolerated were retired by proof-carrying replay and are deliberately
///   not accepted here.
/// - a typed `SketchError::RestoreConflicts` refusal against a plain
///   (non-`PlaceTextCompound`) `CreatedObject`'s removed scaffolding —
///   proven safe, atomic, document-untouched by
///   `Document::undo_created_object`'s own push-back; torture mode still
///   panics immediately on any actual corruption regardless of this
///   tolerance, so abandoning the round-trip here never masks a real
///   defect. Narrowed by
///   `Document::peek_undo_action_kind`/`peek_redo_action_kind` to EXACTLY
///   that one documented-intended case — mirroring the `UnbuildPushPull`
///   peek-narrowing right below: a `RestoreConflicts` surfacing against
///   `DetachedSketchIsland` (or anything else) is a DIFFERENT, unproven
///   refusal path and must not be silently swallowed here.
///
///   A `PlaceTextCompound` 3D-Text placement is deliberately NOT in this
///   list. `DocOp::TouchGlyphSketch` used to leave untracked geometry
///   sitting on a bundled `CreatedObject`'s removed scaffolding position
///   while `place_text`'s scratch sketch was still live, making
///   `Document::undo_place_text_compound`'s feasibility pre-check refuse
///   typed (pinned, before its deletion, by document.rs's
///   `undo_compound_refuses_atomically_when_a_counter_glyph_kept_the_sketch_live`
///   unit spec). `place_text` now always retires (hides) that sketch
///   before returning (see its cleanup step and
///   `Document::compound_reversal_feasible`'s doc comment), closing the
///   only known window: nothing can touch the sketch while its
///   `PlaceTextCompound` is still pending, so this refusal is expected to
///   never fire again. If it ever does, that is a regression, not a
///   tolerated gap — letting it fail loudly here is the correct trap
///   posture, so `PlaceTextCompound` is not matched below.
///
/// Material replays are deliberately not tolerated: a face-attribute action
/// finds its face again by geometry when a structural undo or redo in
/// between re-mints the handle, so `ReplaceMaterialReplayStale` (and
/// `UnknownFace` from a paint or Position Texture replay) means a kernel bug.
fn is_known_inverse_guard_gap(doc: &Document, e: &DocumentError, redo: bool) -> bool {
    if matches!(e, DocumentError::Sketch(SketchError::RestoreConflicts)) {
        let pending = if redo {
            doc.peek_redo_action_kind()
        } else {
            doc.peek_undo_action_kind()
        };
        return matches!(pending, Some(PendingActionKind::CreatedObject));
    }
    let signature = matches!(
        e,
        DocumentError::InverseFailed(KernelOpError::PushPull(PushPullError::NonManifoldResult))
    );
    let pending = if redo {
        doc.peek_redo_object_op()
    } else {
        doc.peek_undo_object_op()
    };
    signature && matches!(pending, Some(KernelOp::UnbuildPushPull { .. }))
}

/// Every visible object validates and is watertight — WORLD objects via
/// `visible_object_ids`, and every live DEFINITION MEMBER too
/// (component-edit-parity.md phase K2): `debug_validate`'s always-on torture
/// check already runs `validate()` over every live object regardless of
/// ownership, but it does not assert full watertightness, so this test-level
/// check widens to definition members explicitly — the new K2 def-op family
/// (`follow_me_in_instance*`, `boolean_in_component`, `slice_def_member`,
/// `transform_def_member`) all birth or edit members, and a member that
/// merely validates but has opened up (non-manifold, leaky) would otherwise
/// go completely undetected by this harness.
fn check_doc(doc: &Document, step: usize, what: &str) -> Result<(), TestCaseError> {
    for oid in doc.visible_object_ids() {
        let obj = doc.object(oid).expect("visible id resolves");
        if let Err(e) = obj.validate() {
            return Err(TestCaseError::fail(format!(
                "step {step} ({what}): object {oid:?} invalid: {e}"
            )));
        }
        prop_assert_eq!(
            obj.watertight(),
            kernel::WatertightState::Watertight,
            "step {} ({}): object {:?} opened up",
            step,
            what,
            oid
        );
        // The validator ignores shell orientation, so a baked reflection
        // that failed to turn its faces over would pass every check above;
        // a right-side-out closed shell has positive signed volume.
        prop_assert!(
            obj.signed_volume() > 0.0,
            "step {} ({}): object {:?} is inside out",
            step,
            what,
            oid
        );
    }
    for cid in doc.component_ids() {
        let live: Vec<ObjectId> = doc
            .def_members(cid)
            .expect("live component resolves")
            .into_iter()
            .filter(|&o| doc.object(o).is_some())
            .collect();
        for oid in live {
            let obj = doc.object(oid).expect("live member resolves");
            if let Err(e) = obj.validate() {
                return Err(TestCaseError::fail(format!(
                    "step {step} ({what}): definition member {oid:?} invalid: {e}"
                )));
            }
            prop_assert_eq!(
                obj.watertight(),
                kernel::WatertightState::Watertight,
                "step {} ({}): definition member {:?} opened up",
                step,
                what,
                oid
            );
            // As for world objects: a right-side-out closed shell has
            // positive signed volume.
            prop_assert!(
                obj.signed_volume() > 0.0,
                "step {} ({}): definition member {:?} is inside out",
                step,
                what,
                oid
            );
        }
    }
    check_sketch_regions(doc, step, what)?;
    // The definition-sketch table keeps its own reverse index; the two
    // maps must agree after every op, undo and redo.
    prop_assert!(
        doc.def_sketch_index_agrees(),
        "step {} ({}): definition-sketch reverse index disagrees",
        step,
        what
    );
    Ok(())
}

/// After a blend edit, the edited object's blends answer the same from
/// copies of the document that store it another way, the reopened one
/// among them (`common/blend_twin.rs`).
fn check_blend_twins(doc: &Document, step: usize, op: &DocOp) -> Result<(), TestCaseError> {
    let obj_sel = match op {
        DocOp::Blend { obj_sel, .. }
        | DocOp::ChamferUneven { obj_sel, .. }
        | DocOp::ResizeUneven { obj_sel, .. }
        | DocOp::RemoveBlend { obj_sel, .. }
        | DocOp::ResizeBlend { obj_sel, .. } => *obj_sel,
        _ => return Ok(()),
    };
    let Some(object) = nth(&doc.visible_object_ids(), obj_sel) else {
        return Ok(());
    };
    let faults = blend_twin::fuzz_faults(doc, object);
    prop_assert!(
        faults.is_empty(),
        "step {step} ({op:?}): blend twins:\n{}",
        faults.join("\n")
    );
    Ok(())
}

/// `save` determinism and `load(save())` state-hash fidelity.
fn check_persistence(doc: &Document, what: &str) -> Result<(), TestCaseError> {
    let bytes = doc.save();
    prop_assert_eq!(&bytes, &doc.save(), "{}: save is not deterministic", what);
    let reloaded = match Document::load(&bytes) {
        Ok(d) => d,
        Err(e) => {
            return Err(TestCaseError::fail(format!(
                "{what}: load(save(doc)) failed: {e}"
            )));
        }
    };
    prop_assert_eq!(
        reloaded.state_hash(),
        doc.state_hash(),
        "{}: state hash changed across save/load",
        what
    );
    prop_assert_eq!(
        &reloaded.save(),
        &bytes,
        "{}: save -> load -> save is not byte-identical",
        what
    );
    carry_oracle::check_main(doc)
        .map_err(|e| TestCaseError::fail(format!("{what}: carry oracle: {e}")))?;
    Ok(())
}

/// KB-22: `save()` returns and its bytes reopen, and every sketch the
/// document enumerates (world sketches plus each live definition's own)
/// names an owning definition that is itself enumerable. Run after every
/// op, undo, and redo — lighter than [`check_persistence`] (no state-hash or
/// byte comparison), so the full unwind/replay can afford it at each step.
fn check_save_and_sketch_owners(doc: &Document, what: &str) -> Result<(), TestCaseError> {
    let comps = doc.component_ids();
    let mut sketches = doc.sketch_ids();
    for &cid in &comps {
        sketches.extend(
            doc.def_member_sketches(cid)
                .expect("live component resolves")
                .into_iter()
                .filter(|&s| doc.sketch(s).is_some()),
        );
    }
    for sid in sketches {
        if let Some(owner) = doc.sketch_owner_component(sid) {
            prop_assert!(
                comps.contains(&owner),
                "{}: sketch {:?} is owned by {:?}, which is not enumerable",
                what,
                sid,
                owner
            );
        }
    }
    let bytes = doc.save();
    if let Err(e) = Document::load(&bytes) {
        return Err(TestCaseError::fail(format!(
            "{what}: load(save(doc)) failed: {e}"
        )));
    }
    carry_oracle::check_main(doc)
        .map_err(|e| TestCaseError::fail(format!("{what}: carry oracle: {e}")))?;
    Ok(())
}

/// Canonical, slot-order-independent document fingerprint: per visible
/// object, its sorted vertex positions (rounded well below any op tolerance)
/// and sorted face sizes; plus node/instance/component counts. Two documents
/// with equal fingerprints are the same model up to object and face handle
/// renaming (material handles print as they are; they never change within a
/// document).
///
/// Each face's front and back material and texture frame are part of it,
/// keyed by the face's outer-loop positions, so a paint, Replace Material,
/// Delete Material or Position Texture that a full unwind and replay fails to
/// restore shows up as a mismatch. Those actions find their face again by
/// geometry when a structural undo or redo in between re-mints its handle.
fn doc_fingerprint(doc: &Document) -> String {
    let q = |c: f64| (c * 1e7).round() as i64;
    let object_print = |oid: ObjectId| {
        let obj = doc.object(oid).expect("live id resolves");
        let (pts, faces) = obj.to_polygons();
        let mut vs: Vec<(i64, i64, i64)> = pts.iter().map(|p| (q(p.x), q(p.y), q(p.z))).collect();
        vs.sort_unstable();
        let mut sizes: Vec<usize> = faces.iter().map(Vec::len).collect();
        sizes.sort_unstable();
        let mut paint: Vec<String> = obj
            .faces()
            .values()
            .map(|f| {
                let mut ring: Vec<(i64, i64, i64)> = obj
                    .loop_positions(f.outer_loop)
                    .map(|p| (q(p.x), q(p.y), q(p.z)))
                    .collect();
                ring.sort_unstable();
                // A Move maps the frame, so its undo carries float noise.
                let frame = f
                    .uv_frame
                    .map(|u| [u.s.x, u.s.y, u.s.z, u.t.x, u.t.y, u.t.z, u.u0, u.v0].map(q));
                format!("{ring:?}:{:?}/{:?}/{frame:?}", f.material, f.back_material)
            })
            .collect();
        paint.sort_unstable();
        format!("{vs:?}|{sizes:?}|{paint:?}")
    };
    let mut objects: Vec<String> = doc
        .visible_object_ids()
        .into_iter()
        .map(object_print)
        .collect();
    objects.sort_unstable();
    // Definition members are not world objects; fingerprint them per
    // component, and instances by their (quantized) poses, or a replay that
    // corrupts a definition or restores a wrong pose would compare equal.
    // A definition's `members` list stays populated (hidden, not removed)
    // across an undone birth or a `delete_def_member` — component-edit-
    // parity.md phase K1, mirroring how a hidden world object stays listed
    // in its parent group. Only LIVE members are part of the fingerprint;
    // `object_print` would panic on a hidden id.
    let mut defs: Vec<String> = doc
        .component_ids()
        .into_iter()
        .map(|cid| {
            let mut members: Vec<String> = doc
                .def_members(cid)
                .expect("live component resolves")
                .into_iter()
                .filter(|&oid| doc.object(oid).is_some())
                .map(object_print)
                .collect();
            members.sort_unstable();
            format!("{members:?}")
        })
        .collect();
    defs.sort_unstable();
    let mut poses: Vec<Vec<i64>> = doc
        .instance_ids()
        .into_iter()
        .map(|iid| {
            doc.instance_pose(iid)
                .expect("live instance resolves")
                .to_affine()
                .iter()
                .map(|&c| q(c))
                .collect()
        })
        .collect();
    poses.sort_unstable();
    // World sketches, and each definition's OWN (live) def-owned sketches
    // (component-edit-parity.md phase K1 follow-up) — see `sketch_print`.
    // A hidden/consumed def-owned sketch is skipped by `sketch()` returning
    // `None`, exactly like a hidden member is skipped above.
    let mut world_sketches: Vec<String> = doc
        .sketch_ids()
        .into_iter()
        .map(|sid| owned_sketch_print(doc, sid, &object_print))
        .collect();
    world_sketches.sort_unstable();
    let mut def_sketches: Vec<String> = doc
        .component_ids()
        .into_iter()
        .map(|cid| {
            let mut owned: Vec<String> = doc
                .def_member_sketches(cid)
                .expect("live component resolves")
                .into_iter()
                .filter(|&sid| doc.sketch(sid).is_some())
                .map(|sid| owned_sketch_print(doc, sid, &object_print))
                .collect();
            owned.sort_unstable();
            format!("{owned:?}")
        })
        .collect();
    def_sketches.sort_unstable();
    // The movable drawing axes frame (tool-parity design §4): both `Rescale`
    // and `SetAxes` mutate it (directly or, for `Rescale`, only its origin —
    // see `Document::rescale_document`'s doc comment), so it must be in the
    // fingerprint or a replay that drops/corrupts it compares equal to one
    // that doesn't.
    let axes = doc.axes();
    let axes_print = (
        q(axes.origin.x),
        q(axes.origin.y),
        q(axes.origin.z),
        q(axes.x.x),
        q(axes.x.y),
        q(axes.x.z),
        q(axes.y.x),
        q(axes.y.y),
        q(axes.y.z),
    );
    // Annotations: kind + quantized geometry + whether each anchor still
    // names a node + `detached`. Quantized for the same reason object
    // vertices are: re-anchoring composes transforms exactly like a baked
    // object move does, so it inherits the identical ulp-noise trap.
    // Node identity is deliberately NOT embedded (ids can differ across a
    // hypothetical fresh replay, matching the id-independent philosophy
    // `object_print` above already follows); "has a node" is enough to catch
    // a reanchor/detach regression.
    let mut annotations: Vec<String> = doc
        .annotations()
        .into_iter()
        .map(|(_, a, detached)| annotation_print(&a, detached, q))
        .collect();
    annotations.sort_unstable();
    format!(
        "objs={objects:?} defs={defs:?} poses={poses:?} groups={} \
         world_sketches={world_sketches:?} def_sketches={def_sketches:?} axes={axes_print:?} \
         annotations={annotations:?}",
        doc.group_ids().len()
    )
}

/// Canonical, id-independent fingerprint of one sketch's geometry: sorted
/// (quantized-position) edge endpoint pairs plus region count. The
/// def-owned-sketch analog of `object_print` in `doc_fingerprint` — added
/// alongside `DocOp::DrawInInstance` (component-edit-parity.md phase K1
/// follow-up), which, unlike `DrawAndExtrudeInInstance`, can leave a LIVE
/// def-owned sketch standing at a fingerprinted state; without this, a
/// `make_unique`/`explode_instance` bug that corrupts a cloned/baked sketch
/// (but leaves every Object alone) would go completely undetected by the
/// round-trip check below.
type QuantizedPoint = (i64, i64, i64);

fn sketch_print(s: &kernel::Sketch) -> String {
    let q = |c: f64| (c * 1e7).round() as i64;
    let qp = |p: Point3| (q(p.x), q(p.y), q(p.z));
    let mut edges: Vec<(QuantizedPoint, QuantizedPoint)> = s
        .edges()
        .values()
        .map(|e| {
            let a = qp(s.vertices()[e.from].position);
            let b = qp(s.vertices()[e.to].position);
            if a <= b { (a, b) } else { (b, a) }
        })
        .collect();
    edges.sort_unstable();
    format!("{edges:?}|regions={}", s.regions().len())
}

/// [`sketch_print`] plus, for an object-owned sketch, the owner's geometry
/// fingerprint — so a replay that drops, re-points, or mis-moves an owner
/// link (the `object_sketches` table) compares unequal.
fn owned_sketch_print(
    doc: &Document,
    sid: kernel::SketchId,
    object_print: &dyn Fn(ObjectId) -> String,
) -> String {
    let base = sketch_print(doc.sketch(sid).expect("live id resolves"));
    match doc.sketch_owner_object(sid) {
        Some(owner) => format!("{base}@{}", object_print(owner)),
        None => base,
    }
}

/// Quantized, id-independent fingerprint of one annotation — see
/// `doc_fingerprint`'s doc comment for why quantization is needed here too.
fn annotation_print(a: &Annotation, detached: bool, q: impl Fn(f64) -> i64) -> String {
    let qp = |p: Point3| (q(p.x), q(p.y), q(p.z));
    let qv = |v: Vec3| (q(v.x), q(v.y), q(v.z));
    // Quantized plane identity: normal direction plus the representative
    // point `Plane::point()` returns — covers a plane re-derivation
    // regression (findings around `LinearDimension`'s one-anchor-touched
    // re-derivation and `RadialDimension`'s frozen curve) that a print
    // omitting the plane entirely would silently miss.
    let qplane = |p: &Plane| (qv(p.normal()), qp(p.point()));
    let has_node = |anchor: &Anchor| anchor.node.is_some();
    match a {
        Annotation::LinearDimension {
            a,
            b,
            offset,
            plane,
            text_override,
        } => format!(
            "linear|{}|{:?}|{}|{:?}|{:?}|{:?}|{text_override:?}|{detached}",
            has_node(a),
            qp(a.point),
            has_node(b),
            qp(b.point),
            qv(*offset),
            qplane(plane),
        ),
        Annotation::RadialDimension {
            anchor,
            kind,
            curve,
            leader_dir,
            text_override,
        } => {
            let radius = q(curve.radius);
            format!(
                "radial|{}|{:?}|{kind:?}|{radius}|{:?}|{:?}|{:?}|{text_override:?}|{detached}",
                has_node(anchor),
                qp(anchor.point),
                qp(curve.center),
                qplane(&curve.plane),
                qv(*leader_dir),
            )
        }
        Annotation::LeaderText {
            anchor,
            offset,
            text,
        } => format!(
            "leader|{}|{:?}|{:?}|{text:?}|{detached}",
            has_node(anchor),
            qp(anchor.point),
            qv(*offset),
        ),
    }
}

/// The live world sketches the free-sketch ops (draw, move, drag, remove)
/// pick from: not object-owned, and on a horizontal plane. Those ops assume
/// a ground-style sketch (their lattice moves are XY translations, which
/// keep a horizontal sketch in plane), which an object-owned sketch on an
/// arbitrary face plane is not — nor is a sketch that was owned and then
/// freed again by an undo. An owned sketch is exercised through the ops
/// that carry it (transforms, push/pull, booleans, slices, duplicates,
/// sessions, undo/redo) and [`DocOp::OwnSketch`] itself.
fn free_sketch_ids(doc: &Document) -> Vec<kernel::SketchId> {
    doc.sketch_ids()
        .into_iter()
        .filter(|&s| doc.sketch_owner_object(s).is_none())
        .filter(|&s| {
            let n = doc.sketch(s).expect("live id").plane().normal();
            n.x == 0.0 && n.y == 0.0
        })
        .collect()
}

/// The ground sketch the world-sketch ops draw on: the first live world
/// sketch lying on the z = 0 plane facing +z, or a fresh one.
fn ground_sketch(doc: &mut Document) -> kernel::SketchId {
    let found = free_sketch_ids(doc).into_iter().find(|&sid| {
        let sk = doc.sketch(sid).expect("live id");
        let plane = sk.plane();
        let n = plane.normal();
        // A detached shape is no ground drawing: it joins nothing.
        !sk.detached() && n.x == 0.0 && n.y == 0.0 && n.z == 1.0 && plane.point().z == 0.0
    });
    found.unwrap_or_else(|| {
        let plane = Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
            .expect("unit normal");
        doc.add_sketch(plane)
    })
}

/// The live world detached sketches ([`DocOp::EditDetached`] and
/// [`DocOp::ExtrudeDetached`] pick from these), in id order.
fn detached_sketch_ids(doc: &Document) -> Vec<kernel::SketchId> {
    let mut ids: Vec<kernel::SketchId> = doc
        .sketch_ids()
        .into_iter()
        .filter(|&s| doc.sketch(s).expect("live id").detached())
        .collect();
    ids.sort_unstable();
    ids
}

/// Every live world detached sketch as it stands.
fn detached_snapshot(doc: &Document) -> Vec<(kernel::SketchId, kernel::Sketch)> {
    detached_sketch_ids(doc)
        .into_iter()
        .map(|s| (s, doc.sketch(s).expect("live id").clone()))
        .collect()
}

/// The sketch `op` itself edits, resolved against `doc` BEFORE it applies:
/// the free-sketch ops' and the detached ops' picks. Any other detached
/// sketch must come through the op unchanged.
fn op_target_sketch(doc: &Document, op: &DocOp) -> Option<kernel::SketchId> {
    match *op {
        DocOp::MoveIsland { sk_sel, .. }
        | DocOp::MoveIslands { sk_sel, .. }
        | DocOp::RemoveSketchEdge { sk_sel, .. }
        | DocOp::MoveSketchVertex { sk_sel, .. }
        | DocOp::OffsetRegion { sk_sel, .. }
        | DocOp::RefacetCurve { sk_sel, .. } => nth(&free_sketch_ids(doc), sk_sel),
        DocOp::EditDetached { sk_sel, .. } | DocOp::ExtrudeDetached { sk_sel, .. } => {
            nth(&detached_sketch_ids(doc), sk_sel)
        }
        _ => None,
    }
}

/// A detached draw's or edit's own gesture, recorded by the op as it
/// applies, from the state before the step (wireframe faces §16 R34): the
/// plane and the gesture's own vertices (never read back from the sketch
/// after the op, or a wrongly taken line would prove its own linkage).
#[derive(Debug, Clone)]
struct Gesture {
    plane: Plane,
    verts: Vec<Point3>,
    /// The segments the gesture drew (or moved to).
    segs: Vec<Seg>,
    /// The sketches the step's report names: those it wrote on its plane
    /// and those the close pass closed a face in.
    made: Vec<kernel::SketchId>,
}

thread_local! {
    static GESTURE: std::cell::RefCell<Option<Gesture>> = const { std::cell::RefCell::new(None) };
}

fn record_gesture(plane: Plane, verts: Vec<Point3>, segs: Vec<Seg>, report: &kernel::DraftReport) {
    let mut made = report.sketches.clone();
    made.extend(report.faces_closed.iter().copied());
    GESTURE.with(|g| {
        *g.borrow_mut() = Some(Gesture {
            plane,
            verts,
            segs,
            made,
        })
    });
}

fn take_gesture() -> Option<Gesture> {
    GESTURE.with(|g| g.borrow_mut().take())
}

/// Detached shapes §3.8 and wireframe faces §16 R34: no live detached
/// sketch is object-owned (I9), and every detached sketch of `before` other
/// than the one `op` itself edits (`target`) comes through the op as the
/// rules allow. After a detached draw or edit whose gesture was recorded
/// (`gesture`), [`check_detached_take`] (R34); after any other op, a live
/// one is `==` (plane, flag, drawing, handles): no plane arrangement ever
/// reached it. Undo, redo, a rollback to a compound's begin (`rolled_back`)
/// and a whole-document rescale legitimately change every sketch and are
/// not checked.
fn check_detached_untouched(
    doc: &Document,
    step: usize,
    op: &DocOp,
    before: &[(kernel::SketchId, kernel::Sketch)],
    target: Option<kernel::SketchId>,
    gesture: Option<&Gesture>,
    rolled_back: bool,
) -> Result<(), TestCaseError> {
    for s in detached_sketch_ids(doc) {
        prop_assert!(
            doc.sketch_owner_object(s).is_none(),
            "step {}: detached sketch {:?} is object-owned (I9)",
            step,
            s
        );
    }
    if rolled_back || matches!(op, DocOp::Undo | DocOp::Redo | DocOp::Rescale { .. }) {
        return Ok(());
    }
    if let Some(g) = gesture
        && matches!(
            op,
            DocOp::DrawDetached { .. } | DocOp::FrozenFaceDraft { .. } | DocOp::EditDetached { .. }
        )
    {
        return check_detached_take(doc, step, op, before, target, g);
    }
    for (s, sk) in before {
        if Some(*s) == target {
            continue;
        }
        if let Some(now) = doc.sketch(*s) {
            prop_assert!(
                now == sk,
                "step {} ({:?}): detached sketch {:?} changed",
                step,
                op,
                s
            );
        }
    }
    Ok(())
}

type Seg = (Point3, Point3);

/// Whether `c–d` lies along `a–b` (both ends within `POINT_MERGE` of it), as
/// `draft.rs`'s `along`.
fn seg_along(c: Point3, d: Point3, a: Point3, b: Point3) -> bool {
    let near = |p: Point3| {
        let ab = b - a;
        let len2 = ab.length_squared();
        if len2 <= 0.0 {
            return p.approx_eq(a, kernel::tol::POINT_MERGE);
        }
        let t = ((p - a).dot(ab) / len2).clamp(0.0, 1.0);
        (a + ab * t - p).length() <= kernel::tol::POINT_MERGE
    };
    near(c) && near(d)
}

/// The parts of `a–b` that no segment of `cover` lying along its line
/// covers, as parameter intervals mapped back to points; parts no longer
/// than `POINT_MERGE` are none.
fn gaps(a: Point3, b: Point3, cover: &[Seg]) -> Vec<Seg> {
    let ab = b - a;
    let len2 = ab.length_squared();
    if len2 <= 0.0 {
        return Vec::new();
    }
    let len = len2.sqrt();
    let m = kernel::tol::POINT_MERGE;
    let on_line = |p: Point3| ab.cross(p - a).length() / len <= m;
    let mut spans: Vec<(f64, f64)> = cover
        .iter()
        .filter(|&&(c, d)| on_line(c) && on_line(d))
        .map(|&(c, d)| {
            let (tc, td) = ((c - a).dot(ab) / len2, (d - a).dot(ab) / len2);
            (tc.min(td), tc.max(td))
        })
        .collect();
    spans.sort_by(|x, y| x.0.total_cmp(&y.0));
    let eps = m / len;
    let mut out = Vec::new();
    let mut at = 0.0f64;
    for (lo, hi) in spans {
        if lo > at + eps && at < 1.0 {
            out.push((at, lo.min(1.0)));
        }
        at = at.max(hi);
    }
    if at < 1.0 - eps {
        out.push((at, 1.0));
    }
    out.into_iter()
        .filter(|&(t0, t1)| (t1 - t0) * len > m)
        .map(|(t0, t1)| (a + ab * t0, a + ab * t1))
        .collect()
}

/// `sk`'s edges as position pairs, with the analytic circle of the chain
/// each lies on.
fn edges_of(sk: &kernel::Sketch) -> Vec<(Seg, Option<kernel::CurveAnalytic>)> {
    let pos = |v| sk.vertices()[v].position;
    sk.edges()
        .values()
        .map(|e| {
            (
                (pos(e.from), pos(e.to)),
                e.curve.and_then(|c| sk.curve_analytic(c)),
            )
        })
        .collect()
}

/// Every region's ring segments (outer and holes) of `sk`.
fn ring_segments(sk: &kernel::Sketch) -> Vec<Seg> {
    let pos = |v| sk.vertices()[v].position;
    let mut out = Vec::new();
    for r in sk.regions().values() {
        for ring in std::iter::once(&r.outer).chain(r.holes.iter()) {
            for i in 0..ring.len() {
                out.push((pos(ring[i]), pos(ring[(i + 1) % ring.len()])));
            }
        }
    }
    out
}

/// Region `r` of `sk` by ring geometry: each ring's points sorted, the
/// outer ring first, then the holes sorted.
fn region_key(sk: &kernel::Sketch, r: &kernel::SketchRegion) -> Vec<Vec<Point3>> {
    let pos = |v| sk.vertices()[v].position;
    let key = |ring: &[kernel::SketchVertexId]| {
        let mut pts: Vec<Point3> = ring.iter().map(|&v| pos(v)).collect();
        pts.sort_by(|p, q| {
            p.x.total_cmp(&q.x)
                .then(p.y.total_cmp(&q.y))
                .then(p.z.total_cmp(&q.z))
        });
        pts
    };
    let mut holes: Vec<Vec<Point3>> = r.holes.iter().map(|h| key(h)).collect();
    holes.sort_by(|p, q| {
        p.first()
            .map(|a| (a.x, a.y, a.z))
            .partial_cmp(&q.first().map(|a| (a.x, a.y, a.z)))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    std::iter::once(key(&r.outer)).chain(holes).collect()
}

/// `sk`'s faced regions by ring geometry ([`region_key`]).
fn faced_rings(sk: &kernel::Sketch) -> Vec<Vec<Vec<Point3>>> {
    sk.regions()
        .values()
        .filter(|r| !r.faceless)
        .map(|r| region_key(sk, r))
        .collect()
}

fn same_region(a: &[Vec<Point3>], b: &[Vec<Point3>]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|(p, q)| p.approx_eq(*q, kernel::tol::POINT_MERGE))
        })
}

/// Wireframe faces §16 R34, after a detached draw or edit: with G the
/// step's sketches (the target, and the sketches the step's report names:
/// the drawn one, and those the close pass closed a face in),
/// P the gesture's plane and V its own vertices (`gesture`, from the state
/// before the step), S the detached sketches of `before` whose edges lying
/// in P the closure from V through shared ends reaches, and F the faced
/// regions G holds after the step that it did not hold before (by ring
/// geometry), every other detached sketch D of `before`:
/// 1. not in S: live and `==`;
/// 2. in S, live: same plane and flag, the same faced regions (by ring
///    geometry), every edge lying along one edge it held before with that
///    edge's curve kind and circle, and no new edge;
/// 3. every part it lost lay on an old edge of D bounding no region of D,
///    lies along edges of regions in F, and lay in P;
/// 4. every part of an edge of a region in F that the gesture did not draw
///    itself and that the target did not already hold before the step,
///    lying along a loose old edge of a sketch in S, is no longer held
///    there (a take that copied and left the line is no take; a side the
///    gesture drew over another sketch's line is a deliberate copy, R24,
///    R32, and a side the target held before was not made by this step);
/// 5. missing: in S, held no faced region, and every old edge was lost as
///    (3) allows;
///
/// and every segment the gesture drew lies along an edge of G, of a face in
/// F, or of a sketch of S: its drawing is never silently lost.
fn check_detached_take(
    doc: &Document,
    step: usize,
    op: &DocOp,
    before: &[(kernel::SketchId, kernel::Sketch)],
    target: Option<kernel::SketchId>,
    g: &Gesture,
) -> Result<(), TestCaseError> {
    let m = kernel::tol::POINT_MERGE;
    let in_p = |q: Point3| g.plane.signed_distance(q).abs() <= kernel::tol::PLANE_DIST;
    // ---- S: the connected set over the before snapshot ----
    let in_plane: Vec<(kernel::SketchId, Seg)> = before
        .iter()
        .flat_map(|(s, sk)| {
            edges_of(sk)
                .into_iter()
                .map(move |(e, _)| (*s, e))
                .filter(|&(_, (a, b))| in_p(a) && in_p(b))
        })
        .collect();
    let mut shape: Vec<Point3> = g.verts.clone();
    let at = |shape: &[Point3], p: Point3| shape.iter().any(|&q| q.approx_eq(p, m));
    let mut reached = vec![false; in_plane.len()];
    loop {
        let mut grew = false;
        for (k, &(_, (a, b))) in in_plane.iter().enumerate() {
            if reached[k] || !(at(&shape, a) || at(&shape, b)) {
                continue;
            }
            reached[k] = true;
            grew = true;
            for p in [a, b] {
                if !at(&shape, p) {
                    shape.push(p);
                }
            }
        }
        if !grew {
            break;
        }
    }
    let in_s: std::collections::BTreeSet<kernel::SketchId> = in_plane
        .iter()
        .zip(&reached)
        .filter(|&(_, &r)| r)
        .map(|(&(s, _), _)| s)
        .collect();
    // ---- G and F ----
    let mut g_ids: Vec<kernel::SketchId> = g.made.clone();
    g_ids.extend(target);
    g_ids.sort_unstable();
    g_ids.dedup();
    let target_before: Vec<Vec<Vec<Point3>>> = target
        .and_then(|t| before.iter().find(|(s, _)| *s == t))
        .map(|(_, sk)| faced_rings(sk))
        .unwrap_or_default();
    let mut f_segs: Vec<Seg> = Vec::new();
    for &s in &g_ids {
        let Some(sk) = doc.sketch(s) else { continue };
        let pos = |v| sk.vertices()[v].position;
        for r in sk.regions().values().filter(|r| !r.faceless) {
            let key = region_key(sk, r);
            if Some(s) == target && target_before.iter().any(|t| same_region(t, &key)) {
                continue;
            }
            for ring in std::iter::once(&r.outer).chain(r.holes.iter()) {
                for i in 0..ring.len() {
                    f_segs.push((pos(ring[i]), pos(ring[(i + 1) % ring.len()])));
                }
            }
        }
    }
    let by_f = |(a, b): Seg| in_p(a) && in_p(b) && gaps(a, b, &f_segs).is_empty();
    // ---- each other detached sketch of before ----
    for (d, old) in before {
        if Some(*d) == target {
            continue;
        }
        let now = doc.sketch(*d);
        if !in_s.contains(d) {
            prop_assert!(
                now == Some(old),
                "step {} ({:?}): detached sketch {:?} the gesture does not reach changed (R34 1)",
                step,
                op,
                d
            );
            continue;
        }
        let old_edges = edges_of(old);
        let old_rings = ring_segments(old);
        let loose = |(a, b): Seg| {
            !old_rings.iter().any(|&(c, e)| {
                (a.approx_eq(c, m) && b.approx_eq(e, m)) || (a.approx_eq(e, m) && b.approx_eq(c, m))
            })
        };
        let Some(now) = now else {
            prop_assert!(
                faced_rings(old).is_empty(),
                "step {} ({:?}): faced detached sketch {:?} disappeared (R34 5)",
                step,
                op,
                d
            );
            for &((a, b), _) in &old_edges {
                prop_assert!(
                    loose((a, b)) && by_f((a, b)),
                    "step {} ({:?}): sketch {:?} lost {:?} not into a new face (R34 5)",
                    step,
                    op,
                    d,
                    (a, b)
                );
            }
            continue;
        };
        prop_assert!(
            now.plane() == old.plane() && now.detached() == old.detached(),
            "step {}: sketch {:?} changed plane or kind (R34 2)",
            step,
            d
        );
        let (fo, fn_) = (faced_rings(old), faced_rings(now));
        prop_assert!(
            fo.len() == fn_.len() && fo.iter().all(|r| fn_.iter().any(|x| same_region(r, x))),
            "step {} ({:?}): sketch {:?} faced regions changed (R34 2)",
            step,
            op,
            d
        );
        let new_edges = edges_of(now);
        for &((a, b), curve) in &new_edges {
            let home = old_edges.iter().find(|&&((c, e), _)| seg_along(a, b, c, e));
            prop_assert!(
                home.is_some(),
                "step {} ({:?}): sketch {:?} holds a new edge {:?} (R34 2)",
                step,
                op,
                d,
                (a, b)
            );
            if let Some(&(_, Some(was))) = home {
                prop_assert!(
                    curve.is_some_and(|c| c.kind == was.kind
                        && c.geom.center.approx_eq(was.geom.center, m)
                        && (c.geom.radius - was.geom.radius).abs() <= m),
                    "step {} ({:?}): sketch {:?} edge {:?} lost its curve (R34 2, R30)",
                    step,
                    op,
                    d,
                    (a, b)
                );
            }
        }
        let now_segs: Vec<Seg> = new_edges.iter().map(|&(e, _)| e).collect();
        for &((a, b), _) in &old_edges {
            for part in gaps(a, b, &now_segs) {
                prop_assert!(
                    loose((a, b)) && by_f(part),
                    "step {} ({:?}): sketch {:?} lost {:?} of {:?} not as a take into a new face (R34 3)",
                    step,
                    op,
                    d,
                    part,
                    (a, b)
                );
            }
        }
    }
    // ---- the gesture's own drawing is kept ----
    // Every segment the gesture drew lies along an edge of the step's
    // sketches, of a face it made, or of a sketch of the connected set it
    // reached (drawing over a reached line adds nothing): a drawn edge is
    // never silently lost.
    let mut kept: Vec<Seg> = f_segs.clone();
    for &s in &g_ids {
        if let Some(sk) = doc.sketch(s) {
            kept.extend(edges_of(sk).into_iter().map(|(e, _)| e));
        }
    }
    for (d, _) in before {
        if in_s.contains(d)
            && let Some(sk) = doc.sketch(*d)
        {
            kept.extend(edges_of(sk).into_iter().map(|(e, _)| e));
        }
    }
    for &(a, b) in &g.segs {
        if a.approx_eq(b, m) {
            continue;
        }
        let lost = gaps(a, b, &kept);
        prop_assert!(
            lost.is_empty(),
            "step {} ({:?}): the gesture's segment {:?} lost {:?} (R34)",
            step,
            op,
            (a, b),
            lost
        );
    }
    // ---- (4) the converse: a taken face edge along a loose linked line left home ----
    // What was already the step's: the segments the gesture drew, and the
    // edges the target held before it.
    let mut already: Vec<Seg> = g.segs.clone();
    if let Some((_, sk)) = target.and_then(|t| before.iter().find(|(s, _)| *s == t)) {
        already.extend(edges_of(sk).into_iter().map(|(e, _)| e));
    }
    for (d, old) in before {
        if Some(*d) == target || !in_s.contains(d) {
            continue;
        }
        let Some(now) = doc.sketch(*d) else { continue };
        let old_rings = ring_segments(old);
        let now_segs: Vec<Seg> = edges_of(now).into_iter().map(|(e, _)| e).collect();
        for &((c, e), _) in &edges_of(old) {
            let is_loose = !old_rings.iter().any(|&(x, y)| {
                (c.approx_eq(x, m) && e.approx_eq(y, m)) || (c.approx_eq(y, m) && e.approx_eq(x, m))
            });
            if !is_loose {
                continue;
            }
            // Only the parts of a face edge the gesture did not draw itself
            // and the target did not hold before: a drawn side laid over another sketch's line is a deliberate
            // copy (detached sketches on one plane never arrange together,
            // §16 R6; side-sharing shapes each keep their side, R24, R32),
            // while a take moves the lines the draft gathered.
            let materialized: Vec<Seg> = f_segs
                .iter()
                .filter(|&&(a, b)| seg_along(a, b, c, e))
                .flat_map(|&(a, b)| gaps(a, b, &already))
                .collect();
            for (a, b) in materialized {
                // No positive-length part of a–b is still held by D.
                let still: Vec<Seg> = now_segs
                    .iter()
                    .copied()
                    .filter(|&(p, q)| seg_along(p, q, c, e))
                    .collect();
                let uncovered = gaps(a, b, &still);
                let left: f64 = uncovered.iter().map(|&(p, q)| (q - p).length()).sum();
                prop_assert!(
                    ((b - a).length() - left).abs() <= 2.0 * m,
                    "step {} ({:?}): face edge {:?} along loose line of {:?} was copied, not taken (R34 4)",
                    step,
                    op,
                    (a, b),
                    d
                );
            }
        }
    }
    Ok(())
}

/// An in-plane basis of `n`.
fn plane_basis_of(n: Vec3) -> (Vec3, Vec3) {
    let helper = if n.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let u = n.cross(helper).normalized().expect("non-parallel helper");
    (u, n.cross(u))
}

fn lattice_translation(dx: i32, dy: i32) -> Transform {
    Transform::translation(Vec3::new(f64::from(dx) * 0.5, f64::from(dy) * 0.5, 0.0))
}

/// Every world and definition-owned sketch handle.
fn all_sketch_ids(doc: &Document) -> Vec<kernel::SketchId> {
    let mut ids = doc.sketch_ids();
    for cid in doc.component_ids() {
        if let Some(owned) = doc.def_member_sketches(cid) {
            ids.extend(owned);
        }
    }
    ids
}

/// Every region of every live sketch has simple rings (no ring visits a
/// vertex twice: a walk through a touch point is split there), and yields a
/// valid `Profile` unless two of its rings share a vertex (a hole touching
/// the outer ring or another hole at one point — a region the arrangement
/// reports but no single manifold solid can be extruded from, refused
/// typed as `RegionTouchesHole`).
fn check_sketch_regions(doc: &Document, step: usize, what: &str) -> Result<(), TestCaseError> {
    for sid in all_sketch_ids(doc) {
        let Some(sk) = doc.sketch(sid) else { continue };
        for (rid, r) in sk.regions() {
            let rings: Vec<&Vec<kernel::SketchVertexId>> =
                std::iter::once(&r.outer).chain(r.holes.iter()).collect();
            for ring in &rings {
                let mut seen = std::collections::BTreeSet::new();
                if !ring.iter().all(|v| seen.insert(*v)) {
                    return Err(TestCaseError::fail(format!(
                        "step {step} ({what}): sketch {sid:?} region {rid:?} has a ring \
                         visiting a vertex twice"
                    )));
                }
            }
            let touching = (0..rings.len()).any(|i| {
                (i + 1..rings.len()).any(|j| rings[i].iter().any(|v| rings[j].contains(v)))
            });
            match sk.profile(rid) {
                Err(e) if !touching => {
                    return Err(TestCaseError::fail(format!(
                        "step {step} ({what}): sketch {sid:?} region {rid:?} has no profile: {e:?}"
                    )));
                }
                Ok(_) if touching => {
                    return Err(TestCaseError::fail(format!(
                        "step {step} ({what}): sketch {sid:?} region {rid:?} with touching \
                         rings gave a profile"
                    )));
                }
                Err(e) if touching && e != SketchError::RegionTouchesHole => {
                    return Err(TestCaseError::fail(format!(
                        "step {step} ({what}): sketch {sid:?} region {rid:?} with touching \
                         rings refused as {e:?}, not RegionTouchesHole"
                    )));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

/// A small triangle strictly inside the `face_sel`-th face of `obj`, on the
/// face's own plane: the three corners, the face's interior point, and the
/// face normal. `None` when the face is too small or has no clear interior
/// point (the loop centroid must lie inside the outer loop and outside
/// every hole, with clearance from every boundary edge).
fn interior_triangle(
    obj: &kernel::Object,
    face_sel: usize,
    turn: f64,
) -> Option<([Point3; 3], Point3, Vec3)> {
    let faces = obj.faces();
    let fid = faces.keys().nth(face_sel % faces.len())?;
    let face = &faces[fid];
    let n = face.plane.normal();
    let outer: Vec<Point3> = obj.loop_positions(face.outer_loop).collect();
    let holes: Vec<Vec<Point3>> = face
        .inner_loops
        .iter()
        .map(|&l| obj.loop_positions(l).collect())
        .collect();
    // In-plane basis.
    let helper = if n.x.abs() < 0.9 {
        Vec3::new(1.0, 0.0, 0.0)
    } else {
        Vec3::new(0.0, 1.0, 0.0)
    };
    let u = n.cross(helper).normalized().ok()?;
    let v = n.cross(u);
    let k = 1.0 / outer.len() as f64;
    let c = outer
        .iter()
        .fold(Point3::ORIGIN, |acc, &q| acc + q.to_vec() * k);
    let to2 = |q: Point3| ((q - c).dot(u), (q - c).dot(v));
    let inside = |poly: &[Point3]| {
        let pts: Vec<(f64, f64)> = poly.iter().map(|&q| to2(q)).collect();
        let mut hit = false;
        let mut j = pts.len() - 1;
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[j]);
            if (a.1 > 0.0) != (b.1 > 0.0) && 0.0 < (b.0 - a.0) * (0.0 - a.1) / (b.1 - a.1) + a.0 {
                hit = !hit;
            }
            j = i;
        }
        hit
    };
    if !inside(&outer) || holes.iter().any(|h| inside(h)) {
        return None;
    }
    // Clearance: distance from the centroid to every boundary edge.
    let mut dmin = f64::MAX;
    for poly in std::iter::once(&outer).chain(holes.iter()) {
        for i in 0..poly.len() {
            let (a, b) = (to2(poly[i]), to2(poly[(i + 1) % poly.len()]));
            let ab = (b.0 - a.0, b.1 - a.1);
            let len2 = ab.0 * ab.0 + ab.1 * ab.1;
            if len2 < 1e-18 {
                continue;
            }
            let t = (-(a.0 * ab.0 + a.1 * ab.1) / len2).clamp(0.0, 1.0);
            let d = ((a.0 + t * ab.0).powi(2) + (a.1 + t * ab.1).powi(2)).sqrt();
            dmin = dmin.min(d);
        }
    }
    let r = 0.4 * dmin;
    if r.is_nan() || r <= 0.02 {
        return None;
    }
    let corner = |ang: f64| c + u * (r * trig::cos(ang)) + v * (r * trig::sin(ang));
    let tri = [
        corner(turn),
        corner(turn + 2.094_395_1),
        corner(turn + 4.188_790_2),
    ];
    Some((tri, c, n))
}

fn nth<T: Copy>(items: &[T], sel: usize) -> Option<T> {
    if items.is_empty() {
        None
    } else {
        Some(items[sel % items.len()])
    }
}

/// Whether a member anywhere in `def`'s own subtree (through member
/// groups) is frozen: a rebase re-expresses each one (OW-1).
fn def_subtree_frozen(doc: &Document, def: kernel::ComponentId) -> bool {
    let mut stack = doc.def_member_nodes(def).unwrap_or_default();
    while let Some(n) = stack.pop() {
        if let NodeId::Group(g) = n {
            stack.extend(doc.group_members(g).unwrap_or_default());
        } else if doc.node_frozen(n).is_some() {
            return true;
        }
    }
    false
}

/// Whether something is frozen by newer data (a node, or a definition's
/// contents): a whole-document rescale refuses while it is.
fn anything_newer_frozen(doc: &Document) -> bool {
    lock_oracle::all_live_nodes(doc).into_iter().any(|n| {
        matches!(
            doc.node_frozen_reason(n),
            Some(kernel::FreezeReason::Newer { .. })
        )
    }) || doc
        .component_ids()
        .into_iter()
        .any(|c| doc.def_frozen(c).is_some())
}

/// Whether `e` is a freeze refusal the document's state accounts for: a
/// lock while something is locked, newer data (future-proof-files D19)
/// while something is frozen by it.
fn freeze_refusal(e: &DocumentError, locked: bool, newer: bool) -> bool {
    match e {
        DocumentError::LockedNode { .. } => locked,
        DocumentError::NewerNode { .. } => newer,
        _ => false,
    }
}

/// Whether a whole-document rescale must refuse for a lock (OW-1): a live
/// Object or group (definition members included) carries one, or a
/// definition with something to edit (a placement or a member) does.
fn anything_locked(doc: &Document) -> bool {
    if doc
        .live_object_ids()
        .into_iter()
        .any(|o| doc.node_locked(NodeId::Object(o)))
    {
        return true;
    }
    let mut groups: Vec<NodeId> = doc.group_ids().into_iter().map(NodeId::Group).collect();
    for c in doc.component_ids() {
        if doc.component_locked(c) && doc.def_frozen(c).is_some() {
            return true;
        }
        groups.extend(doc.def_member_nodes(c).unwrap_or_default());
    }
    while let Some(n) = groups.pop() {
        if let NodeId::Group(g) = n {
            if doc.node_locked(n) {
                return true;
            }
            groups.extend(doc.group_members(g).unwrap_or_default());
        }
    }
    false
}

/// Builds a glyph-like ring+counter sketch (an outer square with a smaller
/// concentric square hole — `document.rs`'s `glyph_o_sketch` fixture,
/// re-expressed against the public API since this is an external test) at
/// `(x, y)` and extrudes ONLY the ring via `place_text`. `None` on any
/// refusal (typically a degenerate/overlapping position) or if the drawn
/// geometry didn't resolve the expected two regions — always harmless to
/// the caller.
fn place_glyph(doc: &mut Document, x: f64, y: f64, depth: f64) -> Option<()> {
    let plane =
        Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0)).ok()?;
    let sketch = doc.add_sketch(plane);
    doc.begin_sketch_gesture(sketch).ok()?;
    let outer = [
        Point3::new(x - 1.0, y - 1.0, 0.0),
        Point3::new(x + 1.0, y - 1.0, 0.0),
        Point3::new(x + 1.0, y + 1.0, 0.0),
        Point3::new(x - 1.0, y + 1.0, 0.0),
    ];
    let inner = [
        Point3::new(x - 0.4, y - 0.4, 0.0),
        Point3::new(x + 0.4, y - 0.4, 0.0),
        Point3::new(x + 0.4, y + 0.4, 0.0),
        Point3::new(x - 0.4, y + 0.4, 0.0),
    ];
    {
        let sk = doc.sketch_mut(sketch)?;
        for k in 0..4 {
            sk.add_segment(outer[k], outer[(k + 1) % 4]).ok()?;
        }
        for k in 0..4 {
            sk.add_segment(inner[k], inner[(k + 1) % 4]).ok()?;
        }
    }
    doc.end_sketch_gesture(sketch).ok()?;

    let regions: Vec<SketchRegionId> = doc.sketch(sketch)?.regions().keys().collect();
    if regions.len() != 2 {
        // A fuzzed position overlapping earlier geometry can resolve into
        // more/fewer regions than the clean two-loop case — abandon
        // harmlessly rather than guess which one is the "ring".
        return None;
    }
    let ring = regions
        .iter()
        .copied()
        .find(|&r| !doc.sketch(sketch).unwrap().regions()[r].holes.is_empty())?;

    let (_component, _instance, _change) = doc
        .place_text(sketch, &[ring], depth, "Fuzz Glyph".to_string(), None)
        .ok()?;
    Some(())
}

/// Applies one abstract op. `materials` is the fixed palette `seed_materials`
/// built up front (paint ops resolve their `mat_sel`/`from_sel`/`to_sel`
/// against it).
/// Whether face `f` of `obj` lies on `plane` (same facing, every outer
/// vertex within a nanometre) — the drafting engine's own criterion.
fn fuzz_face_on_plane(obj: &kernel::Object, f: FaceId, plane: &Plane) -> bool {
    let face = &obj.faces()[f];
    (face.plane.normal() - plane.normal()).length() < 1e-9
        && obj
            .loop_positions(face.outer_loop)
            .all(|p| plane.signed_distance(p).abs() < 1e-9)
}

/// The solids' own edges on `plane`: edges of a face on the plane whose
/// other side is not (the drafting engine never moves or removes these).
fn fixed_segments(doc: &Document, objs: &[ObjectId], plane: &Plane) -> Vec<(Point3, Point3)> {
    let mut out = Vec::new();
    for &o in objs {
        let obj = doc.object(o).expect("visible");
        let face_of = |h| obj.loops()[obj.half_edges()[h].loop_id].face;
        for (e, ed) in obj.edges().iter() {
            let fa = face_of(ed.half_edge);
            let on_a = fuzz_face_on_plane(obj, fa, plane);
            let on_b = ed
                .twin_half_edge
                .is_some_and(|t| fuzz_face_on_plane(obj, face_of(t), plane));
            if on_a != on_b || (on_a && ed.twin_half_edge.is_none()) {
                out.push(obj.edge_endpoints(e).expect("live edge"));
            }
        }
    }
    out
}

/// The plane a [`DocOp::Draft`] (or [`DocOp::DrawDetached`]) draws on and
/// its lattice frame (origin, first axis): the `face_sel`-th face of the
/// `obj_sel`-th visible object, anchored at its first outer vertex along
/// its first edge; or the ground, when `ground` or nothing is visible.
/// `None` when the face's first edge has no direction.
fn draft_lattice(
    doc: &Document,
    obj_sel: usize,
    face_sel: usize,
    ground: bool,
) -> Option<(Plane, Point3, Vec3)> {
    let visible = doc.visible_object_ids();
    match nth(&visible, obj_sel).filter(|_| !ground) {
        None => Some((
            Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
                .expect("unit normal"),
            Point3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
        )),
        Some(oid) => {
            let obj = doc.object(oid).expect("visible");
            let f = obj.faces().keys().nth(face_sel % obj.faces().len())?;
            let ring: Vec<Point3> = obj.loop_positions(obj.faces()[f].outer_loop).collect();
            let plane = obj.faces()[f].plane;
            let u = (ring[1] - ring[0]).normalized().ok()?;
            Some((plane, ring[0], u))
        }
    }
}

/// The new sketch among those a detached draw reports. Beside it the draw
/// may report a second one only when it took a line from it: a detached
/// sketch of `before` that held edges and is gone, or no longer holds all
/// of one of them. Whether that take was allowed is [`check_detached_take`]'s to say.
fn new_sketch_of_draw(
    doc: &Document,
    before: &[(kernel::SketchId, kernel::Sketch)],
    reported: &[kernel::SketchId],
) -> Result<kernel::SketchId, String> {
    let (old, new): (Vec<kernel::SketchId>, Vec<kernel::SketchId>) = reported
        .iter()
        .partition(|&&s| before.iter().any(|(b, _)| *b == s));
    let [new] = new[..] else {
        return Err(format!("one new sketch, the draw reports {reported:?}"));
    };
    if old.len() > 1 {
        return Err(format!(
            "at most a second sketch beside the new one, the draw reports {reported:?}"
        ));
    }
    for s in old {
        let Some((_, was)) = before.iter().find(|(b, _)| *b == s) else {
            continue;
        };
        let held: Vec<Seg> = doc
            .sketch(s)
            .map(|now| edges_of(now).into_iter().map(|(e, _)| e).collect())
            .unwrap_or_default();
        let took = edges_of(was)
            .into_iter()
            .any(|((a, b), _)| !gaps(a, b, &held).is_empty());
        if !took {
            return Err(format!(
                "one new sketch, the draw also reports {s:?} and took no line from it"
            ));
        }
    }
    Ok(new)
}

/// One [`DocOp::DrawDetached`]: a new detached shape, one undo step.
#[allow(clippy::too_many_arguments)]
fn apply_draw_detached(
    doc: &mut Document,
    step: usize,
    obj_sel: usize,
    face_sel: usize,
    ground: bool,
    circle: bool,
    a: (i32, i32),
    b: (i32, i32),
    segments: usize,
) -> Result<(), TestCaseError> {
    let Some((plane, origin, u)) = draft_lattice(doc, obj_sel, face_sel, ground) else {
        return Ok(());
    };
    let v = plane.normal().cross(u);
    let at = |x: i32, y: i32| origin + u * (f64::from(x) * 0.5) + v * (f64::from(y) * 0.5);
    let depth0 = doc.undo_depth();
    let before = detached_snapshot(doc);
    let mut drawn: Vec<Point3> = Vec::new();
    let mut segs: Vec<Seg> = Vec::new();
    let result = doc.draft_detached_new(plane, None, "Fuzz detached", |sk| {
        if circle {
            let center = at(a.0, a.1);
            let radius = f64::from(b.0) * 0.5;
            let ring: Vec<Point3> = (0..segments)
                .map(|i| {
                    let t = std::f64::consts::TAU * i as f64 / segments as f64;
                    center + u * (radius * trig::cos(t)) + v * (radius * trig::sin(t))
                })
                .collect();
            drawn.extend(ring.iter().copied());
            segs.extend((0..segments).map(|i| (ring[i], ring[(i + 1) % segments])));
            sk.begin_curve_with(kernel::CurveGeom { center, radius })?;
            for i in 0..segments {
                sk.add_segment(ring[i], ring[(i + 1) % segments])?;
            }
            sk.end_curve();
        } else {
            let (x1, y1) = (a.0 + b.0, a.1 + b.1);
            let c = [at(a.0, a.1), at(x1, a.1), at(x1, y1), at(a.0, y1)];
            drawn.extend(c);
            segs.extend((0..4).map(|k| (c[k], c[(k + 1) % 4])));
            for k in 0..4 {
                sk.add_segment(c[k], c[(k + 1) % 4])?;
            }
        }
        Ok(())
    });
    match result {
        Ok((report, _)) => {
            prop_assert_eq!(doc.undo_depth(), depth0 + 1, "step {}: one undo step", step);
            prop_assert!(
                report.objects.is_empty(),
                "step {}: an object changed",
                step
            );
            let s = new_sketch_of_draw(doc, &before, &report.sketches)
                .map_err(|e| TestCaseError::fail(format!("step {step}: {e}")))?;
            // A donor is no sketch of the step: R34 holds it to take-only.
            let mut own = report.clone();
            own.sketches = vec![s];
            record_gesture(plane, drawn, segs, &own);
            prop_assert!(
                doc.sketch(s).is_some_and(|sk| sk.detached()),
                "step {}: the new sketch is not detached",
                step
            );
            Ok(())
        }
        Err(e) => Err(TestCaseError::fail(format!(
            "step {step}: a detached shape was refused: {e:?} (plane {plane:?})"
        ))),
    }
}

/// One [`DocOp::EditDetached`]: an edit in the sketch's own context.
fn apply_edit_detached(
    doc: &mut Document,
    step: usize,
    sk_sel: usize,
    mode: u8,
    sel: usize,
    d: (i32, i32),
) -> Result<(), TestCaseError> {
    let Some(s) = nth(&detached_sketch_ids(doc), sk_sel) else {
        return Ok(());
    };
    let sk = doc.sketch(s).expect("live").clone();
    let (u, v) = plane_basis_of(sk.plane().normal());
    let by = u * (f64::from(d.0) * 0.5) + v * (f64::from(d.1) * 0.5);
    let units = match doc.detached_sketch_units(s) {
        Ok(units) => units,
        Err(e) => {
            return Err(TestCaseError::fail(format!(
                "step {step}: a detached sketch has no listing: {e:?}"
            )));
        }
    };
    let depth0 = doc.undo_depth();
    // The gesture's own vertices, from the state before the step (§16 R34):
    // the sketch's vertices, and what the edit adds or moves them to.
    let mut drawn: Vec<Point3> = sk.vertices().values().map(|x| x.position).collect();
    let mut segs: Vec<Seg> = Vec::new();
    let result = doc.draft_detached(s, "Fuzz detached edit", |w| {
        match mode {
            0 => {
                if units.units.is_empty() || by.length() == 0.0 {
                    return Ok(());
                }
                let unit = &units.units[sel % units.units.len()];
                // A listed edge that another detached sketch's line from
                // another plane crosses in the lift is there as the pieces
                // that cover it end to end (`Document::draft_edges_for_keys`,
                // how a draft names it): the listing gathers no such line,
                // the draft's lift does.
                let es: Vec<_> = unit
                    .edges
                    .iter()
                    .flat_map(|e| {
                        w.edge_at_positions(e.a, e.b).map_or_else(
                            || pieces_covering(w, e.a, e.b).expect("a listed edge is in the lift"),
                            |id| vec![id],
                        )
                    })
                    .collect();
                for e in &unit.edges {
                    drawn.extend([e.a + by, e.b + by]);
                    segs.push((e.a + by, e.b + by));
                }
                w.apply_transform_edges(&es, &Transform::translation(by))?;
            }
            1 => {
                let es: Vec<_> = w.edges().keys().collect();
                if let Some(e) = nth(&es, sel) {
                    w.remove_edge(e)?;
                }
            }
            _ => {
                let vs: Vec<Point3> = w.vertices().values().map(|x| x.position).collect();
                if let Some(p) = nth(&vs, sel)
                    && by.length() > 0.0
                {
                    drawn.extend([p, p + by]);
                    segs.push((p, p + by));
                    w.add_segment(p, p + by)?;
                }
            }
        }
        Ok(())
    });
    match result {
        Ok((report, _)) => {
            let committed = doc.undo_depth();
            prop_assert!(
                committed == depth0 || committed == depth0 + 1,
                "step {}: a detached edit recorded {} steps",
                step,
                committed.saturating_sub(depth0)
            );
            prop_assert!(
                report.objects.is_empty(),
                "step {}: an object changed",
                step
            );
            prop_assert!(
                report.sketches.iter().all(|&x| x == s),
                "step {}: a detached edit wrote another sketch: {:?}",
                step,
                report.sketches
            );
            if let Some(now) = doc.sketch(s) {
                prop_assert!(now.detached(), "step {}: the sketch lost its flag", step);
            }
            record_gesture(sk.plane(), drawn, segs, &report);
            Ok(())
        }
        Err(e) => Err(TestCaseError::fail(format!(
            "step {step}: a detached edit (mode {mode}) was refused: {e:?}"
        ))),
    }
}

/// The edges of `sk` lying along `a–b` (both ends within
/// [`kernel::tol::POINT_MERGE`] of it), when they cover it end to end;
/// `None` otherwise.
fn pieces_covering(sk: &kernel::Sketch, a: Point3, b: Point3) -> Option<Vec<kernel::SketchEdgeId>> {
    let m = kernel::tol::POINT_MERGE;
    let ab = b - a;
    let len = ab.length();
    let near = |p: Point3| {
        let t = ((p - a).dot(ab) / (len * len)).clamp(0.0, 1.0);
        (a + ab * t - p).length() <= m
    };
    let mut spans: Vec<(f64, f64)> = Vec::new();
    let mut ids = Vec::new();
    for (id, e) in sk.edges().iter() {
        let (p, q) = (sk.vertices()[e.from].position, sk.vertices()[e.to].position);
        if near(p) && near(q) {
            let (tp, tq) = ((p - a).dot(ab) / len, (q - a).dot(ab) / len);
            spans.push((tp.min(tq), tp.max(tq)));
            ids.push(id);
        }
    }
    spans.sort_by(|x, y| x.0.total_cmp(&y.0));
    let mut reach = 0.0;
    for (lo, hi) in spans {
        if lo > reach + m {
            return None;
        }
        reach = f64::max(reach, hi);
    }
    (!ids.is_empty() && reach >= len - m).then_some(ids)
}

/// One [`DocOp::Draft`].
#[allow(clippy::too_many_arguments)]
fn apply_draft(
    doc: &mut Document,
    step: usize,
    obj_sel: usize,
    face_sel: usize,
    ground: bool,
    shape: u8,
    a: (i32, i32),
    b: (i32, i32),
    sel: usize,
    segments: usize,
) -> Result<(), TestCaseError> {
    let visible = doc.visible_object_ids();
    let Some((plane, origin, u)) = draft_lattice(doc, obj_sel, face_sel, ground) else {
        return Ok(());
    };
    let n = plane.normal();
    let v = n.cross(u);
    let at = |x: i32, y: i32| origin + u * (f64::from(x) * 0.5) + v * (f64::from(y) * 0.5);
    // A frozen object takes no part (OW-1, as `draft_participants` has
    // it): drawing on its face is free drawing that does not cut it.
    let objs: Vec<ObjectId> = visible
        .iter()
        .copied()
        .filter(|&o| {
            let obj = doc.object(o).expect("visible");
            obj.faces()
                .keys()
                .any(|f| fuzz_face_on_plane(obj, f, &plane))
                && doc.node_frozen(NodeId::Object(o)).is_none()
        })
        .collect();
    let fixed = fixed_segments(doc, &objs, &plane);
    let before = doc.save();
    let depth0 = doc.undo_depth();
    let erase = shape >= 3;
    // Shapes 4 and 5 act on a drawing unit of the plane, picked from the
    // lift before the draft opens.
    let unit = if shape >= 4 {
        let Ok(pu) = doc.plane_units(plane, None, &objs) else {
            return Ok(());
        };
        if pu.units.is_empty() {
            return Ok(());
        }
        Some(pu.units[sel % pu.units.len()].clone())
    } else {
        None
    };
    let result = doc.draft(plane, None, &objs, "Fuzz draft", |sk| {
        match shape {
            0 => {
                let (x0, y0) = a;
                let (x1, y1) = (a.0 + b.0, a.1 + b.1);
                let c = [at(x0, y0), at(x1, y0), at(x1, y1), at(x0, y1)];
                for k in 0..4 {
                    sk.add_segment(c[k], c[(k + 1) % 4])?;
                }
            }
            1 => {
                let center = at(a.0, a.1);
                let radius = f64::from(b.0) * 0.5;
                let ring: Vec<Point3> = (0..segments)
                    .map(|i| {
                        let t = std::f64::consts::TAU * i as f64 / segments as f64;
                        center + u * (radius * trig::cos(t)) + v * (radius * trig::sin(t))
                    })
                    .collect();
                sk.begin_curve_with(kernel::CurveGeom { center, radius })?;
                for i in 0..segments {
                    sk.add_segment(ring[i], ring[(i + 1) % segments])?;
                }
                sk.end_curve();
            }
            2 => {
                let (p0, p1) = (at(a.0, a.1), at(a.0 + b.0, a.1 + b.1 - 1));
                if (p1 - p0).length() > 1e-6 {
                    sk.add_segment(p0, p1)?;
                }
            }
            4 | 5 => {
                let unit = unit.as_ref().expect("a unit was picked");
                // A listed edge that another plane's line crosses in the
                // lift is there as the pieces that cover it end to end
                // (`Document::draft_edges_for_keys`, how a draft names it).
                let es: Vec<_> = unit
                    .edges
                    .iter()
                    .flat_map(|e| {
                        sk.edge_at_positions(e.a, e.b).map_or_else(
                            || pieces_covering(sk, e.a, e.b).expect("a unit edge in the lift"),
                            |id| vec![id],
                        )
                    })
                    .collect();
                if shape == 4 {
                    let d = u * (f64::from(a.0 - 6) * 0.5) + v * (f64::from(a.1 - 6) * 0.5);
                    sk.apply_transform_edges(&es, &Transform::translation(d))?;
                } else {
                    for e in es {
                        sk.remove_edge(e)?;
                    }
                }
            }
            _ => {
                // Erase an edge that is not one of a solid's own.
                let safe: Vec<_> = sk
                    .edges()
                    .iter()
                    .filter(|(_, e)| {
                        let (p0, p1) =
                            (sk.vertices()[e.from].position, sk.vertices()[e.to].position);
                        let mid = Point3::new(
                            (p0.x + p1.x) / 2.0,
                            (p0.y + p1.y) / 2.0,
                            (p0.z + p1.z) / 2.0,
                        );
                        !fixed.iter().any(|&(c, d)| {
                            let dir = d - c;
                            let t = ((mid - c).dot(dir) / dir.length_squared()).clamp(0.0, 1.0);
                            (c + dir * t - mid).length() < 1e-7
                        })
                    })
                    .map(|(id, _)| id)
                    .collect();
                if let Some(e) = nth(&safe, sel) {
                    sk.remove_edge(e)?;
                }
            }
        }
        Ok(())
    });
    match result {
        Ok(_) => {
            if doc.draft_sketch().is_some() {
                return Err(TestCaseError::fail(format!(
                    "step {step}: a committed draft is still open"
                )));
            }
            let committed = doc.undo_depth();
            if committed != depth0 && committed != depth0 + 1 {
                return Err(TestCaseError::fail(format!(
                    "step {step}: a draft recorded {} undo steps",
                    committed.saturating_sub(depth0)
                )));
            }
            if committed == depth0 && doc.save() != before {
                return Err(TestCaseError::fail(format!(
                    "step {step}: an unrecorded draft changed the document"
                )));
            }
            Ok(())
        }
        Err(DocumentError::DraftBoundaryEdgeTouched) if erase => {
            if doc.save() != before || doc.draft_sketch().is_some() {
                return Err(TestCaseError::fail(format!(
                    "step {step}: a refused draft left a trace"
                )));
            }
            Ok(())
        }
        Err(e) => Err(TestCaseError::fail(format!(
            "step {step}: a draft was refused: {e:?} (shape {shape}, plane {plane:?}, {} objects)",
            objs.len()
        ))),
    }
}

fn apply_doc_op(
    doc: &mut Document,
    step: usize,
    op: &DocOp,
    materials: &[MaterialId],
) -> Result<bool, TestCaseError> {
    match op {
        DocOp::PushPull {
            obj_sel,
            face_sel,
            distance,
        } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible id resolves");
            let Some(face) = obj.faces().keys().nth(face_sel % obj.faces().len()) else {
                return Ok(true);
            };
            let _ = doc.apply_object_op(
                oid,
                KernelOp::PushPull {
                    face,
                    distance: *distance,
                },
            );
        }
        DocOp::SplitFace {
            obj_sel,
            face_sel,
            edge_a,
            edge_b,
            ta,
            tb,
        } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible id resolves");
            let Some(face) = obj.faces().keys().nth(face_sel % obj.faces().len()) else {
                return Ok(true);
            };
            let boundary: Vec<Point3> = obj.loop_positions(obj.faces()[face].outer_loop).collect();
            let sides = boundary.len();
            if sides < 3 {
                return Ok(true);
            }
            let (a, b) = (edge_a % sides, edge_b % sides);
            if a == b {
                return Ok(true);
            }
            let point_on = |i: usize, t: f64| {
                let p = boundary[i];
                let q = boundary[(i + 1) % sides];
                p + (q - p) * t
            };
            let path = vec![point_on(a, *ta), point_on(b, *tb)];
            let _ = doc.apply_object_op(
                oid,
                KernelOp::SplitFace {
                    face,
                    path,
                    restore: None,
                    curves: Vec::new(),
                },
            );
        }
        DocOp::SplitFaceInner {
            obj_sel,
            face_sel,
            shrink,
            staple,
        } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible id resolves");
            let Some(face) = obj.faces().keys().nth(face_sel % obj.faces().len()) else {
                return Ok(true);
            };
            let boundary: Vec<Point3> = obj.loop_positions(obj.faces()[face].outer_loop).collect();
            if boundary.len() < 3 {
                return Ok(true);
            }
            let loop_path: Vec<Point3> = if *staple {
                // Concave staple in the quad's bilinear frame (quad faces
                // only; skewed quads may still reject typed — fine).
                if boundary.len() != 4 {
                    return Ok(true);
                }
                let (o, ua, vb) = (boundary[0], boundary[1], boundary[3]);
                let at = |a: f64, b: f64| o + (ua - o) * a + (vb - o) * b;
                vec![
                    at(0.2, 0.6),
                    at(0.4, 0.6),
                    at(0.4, 0.8),
                    at(0.6, 0.8),
                    at(0.6, 0.6),
                    at(0.8, 0.6),
                    at(0.8, 0.9),
                    at(0.2, 0.9),
                ]
            } else {
                let inv = 1.0 / boundary.len() as f64;
                let c = boundary.iter().fold(Point3::new(0.0, 0.0, 0.0), |acc, p| {
                    Point3::new(acc.x + p.x * inv, acc.y + p.y * inv, acc.z + p.z * inv)
                });
                boundary.iter().map(|&p| c + (p - c) * *shrink).collect()
            };
            let _ = doc.apply_object_op(
                oid,
                KernelOp::SplitFaceInner {
                    face,
                    loop_path,
                    restore: None,
                    curves: Vec::new(),
                    edge_attrs: Vec::new(),
                },
            );
        }
        DocOp::ImprintTouchingLoop {
            obj_sel,
            face_sel,
            edges,
            ts,
            pull_in,
        } => {
            let Some(oid) = nth(&editable_objects(doc), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible id resolves");
            let Some(face) = obj.faces().keys().nth(face_sel % obj.faces().len()) else {
                return Ok(true);
            };
            let boundary: Vec<Point3> = obj.loop_positions(obj.faces()[face].outer_loop).collect();
            let sides = boundary.len();
            if sides < 3 {
                return Ok(true);
            }
            let mut picked: Vec<usize> = edges.iter().map(|e| e % sides).collect();
            picked.sort_unstable();
            picked.dedup();
            if picked.len() != 3 {
                return Ok(true);
            }
            let point_on = |i: usize, t: f64| {
                let p = boundary[i];
                let q = boundary[(i + 1) % sides];
                p + (q - p) * t
            };
            let mut loop_path: Vec<Point3> = (0..3).map(|k| point_on(picked[k], ts[k])).collect();
            if *pull_in {
                let inv = 1.0 / sides as f64;
                let c = boundary.iter().fold(Point3::new(0.0, 0.0, 0.0), |acc, p| {
                    Point3::new(acc.x + p.x * inv, acc.y + p.y * inv, acc.z + p.z * inv)
                });
                loop_path[2] = loop_path[2] + (c - loop_path[2]) * 0.5;
            }
            // On a face that is hole-free and strictly convex with every
            // side at least 0.1 mm and every corner turning by more than
            // 0.06° (sin > 1e-3), the triangle's sides cross the face's
            // open interior, more than POINT_MERGE from every boundary
            // vertex and edge but at its own two or three corners, so the
            // planner must accept it. Elsewhere (a concave face the
            // triangle can leave, a hole it can cross, sides short or
            // nearly collinear enough to put a corner within POINT_MERGE
            // of a side) a typed refusal is a correct answer.
            let normal = obj.faces()[face].plane.normal();
            let must_accept = obj.faces()[face].inner_loops.is_empty()
                && (0..sides).all(|i| {
                    let a = boundary[i];
                    let b = boundary[(i + 1) % sides];
                    let c = boundary[(i + 2) % sides];
                    let (e0, e1) = (b - a, c - b);
                    e0.length() >= 1e-4
                        && e0.cross(e1).dot(normal) > 1e-3 * e0.length() * e1.length()
                })
                && {
                    let (a, b, c) = (loop_path[0], loop_path[1], loop_path[2]);
                    (b - a).cross(c - a).length() > 1e-3 * (b - a).length() * (c - a).length()
                };
            let plane = face_plane(doc, oid, face);
            let clean = doc.object_owned_sketches(oid).is_empty()
                && doc
                    .drawable_objects_on_plane(plane, None)
                    .iter()
                    .all(|&o| o == oid)
                && !free_drawing_on(doc, plane);
            let result = draw_loop(doc, None, oid, face, &loop_path, None);
            assert!(
                !must_accept || result.is_ok(),
                "step {step}: a touching triangle on a convex face was refused: {:?}",
                result.as_ref().err()
            );
            if must_accept
                && clean
                && let Ok((report, _)) = &result
            {
                assert!(
                    report.kept_as_sketch.is_empty(),
                    "step {step}: a touching triangle on a convex face must land as face \
                     topology, not sketch drawing: {report:?}"
                );
            }
        }
        DocOp::TangentCircle {
            obj_sel,
            face_sel,
            side,
            t,
            frac,
            twin,
        } => {
            let Some(oid) = nth(&editable_objects(doc), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible id resolves");
            let Some(face) = obj.faces().keys().nth(face_sel % obj.faces().len()) else {
                return Ok(true);
            };
            let boundary: Vec<Point3> = obj.loop_positions(obj.faces()[face].outer_loop).collect();
            let sides = boundary.len();
            if sides < 3 {
                return Ok(true);
            }
            let normal = obj.faces()[face].plane.normal();
            let i = side % sides;
            let (a, b) = (boundary[i], boundary[(i + 1) % sides]);
            let Ok(along) = (b - a).normalized() else {
                return Ok(true);
            };
            let Ok(inward) = normal.cross(along).normalized() else {
                return Ok(true);
            };
            let touch = a + (b - a) * *t;
            // A radius that keeps the circle off every other side: a
            // fraction of the touch point's clearance to the rest of the
            // boundary along the inward direction, and of the side itself.
            let clearance = (0..sides)
                .filter(|&k| k != i)
                .map(|k| {
                    let (p, q) = (boundary[k], boundary[(k + 1) % sides]);
                    let d = q - p;
                    let len2 = d.length_squared();
                    let u = ((touch - p).dot(d) / len2).clamp(0.0, 1.0);
                    (touch - (p + d * u)).length()
                })
                .fold(f64::INFINITY, f64::min)
                .min((b - a).length() * (*t).min(1.0 - *t));
            let r = 0.4 * frac * clearance;
            if r.is_nan() || r <= 1e-4 {
                return Ok(true);
            }
            let center = touch + inward * r;
            let circle = |c: Point3, rad: f64, start: Vec3| -> Vec<Point3> {
                let side_dir = normal.cross(start);
                (0..24)
                    .map(|k| {
                        let ang = std::f64::consts::TAU * k as f64 / 24.0;
                        c + start * (rad * trig::cos(ang)) + side_dir * (rad * trig::sin(ang))
                    })
                    .collect()
            };
            // Vertex 0 at the touch point, exactly.
            let mut ring = circle(center, r, inward * -1.0);
            ring[0] = touch;
            let g = kernel::CurveGeom { center, radius: r };
            let must_accept = obj.faces()[face].inner_loops.is_empty()
                && (0..sides).all(|k| {
                    let (p, q, c) = (
                        boundary[k],
                        boundary[(k + 1) % sides],
                        boundary[(k + 2) % sides],
                    );
                    let (e0, e1) = (q - p, c - q);
                    e0.length() >= 1e-3
                        && e0.cross(e1).dot(normal) > 1e-3 * e0.length() * e1.length()
                });
            let plane = face_plane(doc, oid, face);
            let clean = doc.object_owned_sketches(oid).is_empty()
                && doc
                    .drawable_objects_on_plane(plane, None)
                    .iter()
                    .all(|&o| o == oid)
                && !free_drawing_on(doc, plane);
            let result = draw_loop(doc, None, oid, face, &ring, Some(g));
            assert!(
                !must_accept || result.is_ok(),
                "step {step}: a tangent circle on a convex face was refused: {:?}",
                result.as_ref().err()
            );
            if must_accept && clean {
                let (report, _) = result.as_ref().expect("accepted");
                assert!(
                    report.kept_as_sketch.is_empty(),
                    "step {step}: a tangent circle on a convex face must land as face \
                     topology: {report:?}"
                );
                let obj = doc.object(oid).expect("live");
                let fplane = obj.faces().values().find(|f| {
                    (f.plane.normal() - normal).length() < 1e-9
                        && f.plane.signed_distance(touch).abs() < 1e-9
                });
                assert!(fplane.is_some(), "step {step}: the face's plane survives");
                if *twin {
                    // A second circle touching the first at its far point,
                    // outside it, when it fits.
                    let far = ring[12];
                    let r2 = 0.25 * r;
                    let c2 = far + inward * r2;
                    let inside =
                        |p: Point3| obj.faces().keys().any(|f| obj.face_contains_point(f, p));
                    let mut ring2 = circle(c2, r2, inward * -1.0);
                    ring2[0] = far;
                    if ring2.iter().skip(1).all(|&p| inside(p)) {
                        let seed = obj
                            .faces()
                            .keys()
                            .find(|&f| obj.face_contains_point(f, c2 + inward * (0.5 * r2)))
                            .unwrap_or(face);
                        let g2 = kernel::CurveGeom {
                            center: c2,
                            radius: r2,
                        };
                        let second = draw_loop(doc, None, oid, seed, &ring2, Some(g2));
                        assert!(
                            second.is_ok(),
                            "step {step}: a circle touching a disc at one point was refused: {:?}",
                            second.err()
                        );
                    }
                }
            }
        }
        DocOp::HoleChord {
            obj_sel,
            face_sel,
            side,
            ts,
            frac,
            merge_back,
        } => {
            let Some(oid) = nth(&editable_objects(doc), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible id resolves");
            let Some(face) = obj.faces().keys().nth(face_sel % obj.faces().len()) else {
                return Ok(true);
            };
            let normal = obj.faces()[face].plane.normal();
            let mut must_accept = false;
            if obj.faces()[face].inner_loops.is_empty() {
                // Only a hole-free rectangle gets the imprint: its centered
                // half-size copy leaves a gap of a quarter of the face's
                // extent on every side, which the cut below stays within.
                let ring: Vec<Point3> = obj.loop_positions(obj.faces()[face].outer_loop).collect();
                let rectangle = ring.len() == 4
                    && (0..4).all(|i| {
                        let e0 = ring[(i + 1) % 4] - ring[i];
                        let e1 = ring[(i + 2) % 4] - ring[(i + 1) % 4];
                        e0.length() >= 1e-3 && e0.dot(e1).abs() <= 1e-9 * e0.length() * e1.length()
                    });
                if !rectangle {
                    return Ok(true);
                }
                let c = ring.iter().fold(Point3::new(0.0, 0.0, 0.0), |acc, p| {
                    Point3::new(acc.x + p.x / 4.0, acc.y + p.y / 4.0, acc.z + p.z / 4.0)
                });
                let loop_path: Vec<Point3> = ring.iter().map(|&p| c + (p - c) * 0.5).collect();
                let imprinted = doc.apply_object_op(
                    oid,
                    KernelOp::SplitFaceInner {
                        face,
                        loop_path,
                        restore: None,
                        curves: Vec::new(),
                        edge_attrs: Vec::new(),
                    },
                );
                assert!(
                    imprinted.is_ok(),
                    "step {step}: a centered half-size imprint on a rectangle was refused: {:?}",
                    imprinted.err()
                );
                must_accept = true;
            }
            let obj = doc.object(oid).expect("visible id resolves");
            let hole = obj.faces()[face].inner_loops[0];
            let ring: Vec<Point3> = obj.loop_positions(hole).collect();
            let n = ring.len();
            let k = side % n;
            let (a, b) = (ring[k], ring[(k + 1) % n]);
            let shortest = (0..n)
                .map(|i| (ring[(i + 1) % n] - ring[i]).length())
                .fold(f64::INFINITY, f64::min);
            // Hole half-edges carry the face on their left.
            let Ok(out) = normal.cross(b - a).normalized() else {
                return Ok(true);
            };
            let d = frac * 0.2 * shortest;
            let (t0, t1) = (ts.0.min(ts.1), ts.0.max(ts.1));
            if t1 - t0 < 0.1 {
                return Ok(true);
            }
            let (pa, pb) = (a + (b - a) * t0, a + (b - a) * t1);
            let path = vec![pa, pa + out * d, pb + out * d, pb];
            let split = doc.apply_object_op(
                oid,
                KernelOp::SplitFace {
                    face,
                    path,
                    restore: None,
                    curves: Vec::new(),
                },
            );
            assert!(
                !must_accept || split.is_ok(),
                "step {step}: a cut around a fresh imprint's edge was refused: {:?}",
                split.as_ref().err()
            );
            if let (Ok((kernel::KernelOpReport::FaceSplit(r), _)), true) = (&split, *merge_back) {
                let faces = doc.object(oid).expect("object").faces().len();
                let merged = doc.apply_object_op(
                    oid,
                    KernelOp::MergeFaces {
                        edge: r.new_edges[0],
                        keep_vertices: Vec::new(),
                    },
                );
                assert!(
                    merged.is_ok(),
                    "step {step}: merging a hole-anchored cut back was refused: {:?}",
                    merged.err()
                );
                assert_eq!(
                    doc.object(oid).expect("object").faces().len(),
                    faces - 1,
                    "step {step}: the merge restores the face count"
                );
            }
        }
        DocOp::BridgeLoop {
            obj_sel,
            face_sel,
            ts,
            frac,
            circle,
        } => {
            let Some((oid, frame)) = two_imprints(doc, *obj_sel, *face_sel, step) else {
                return Ok(true);
            };
            let at = |x: f64, y: f64| frame.0 + frame.1 * x + frame.2 * y;
            let (lu, lv) = (frame.1.length(), frame.2.length());
            let (loop_path, curve) = if *circle {
                // Reaching 0.1–0.2 of the width past the gap's edges, no
                // farther than a quarter of the height up or down.
                let r = ((0.1 + 0.1 * (0.2 + 0.8 * frac)) * lu).min(0.24 * lv);
                if r <= 0.11 * lu {
                    return Ok(true);
                }
                let m = at(0.5, 0.5);
                let (eu, ev) = (frame.1 / lu, frame.2 / lv);
                let ring: Vec<Point3> = (0..24)
                    .map(|i| {
                        let t = std::f64::consts::PI / 24.0
                            + std::f64::consts::TAU * f64::from(i) / 24.0;
                        m + eu * (r * trig::cos(t)) + ev * (r * trig::sin(t))
                    })
                    .collect();
                (
                    ring,
                    Some(kernel::CurveGeom {
                        center: m,
                        radius: r,
                    }),
                )
            } else {
                let (y0, y1) = (0.3 + 0.15 * ts.0, 0.55 + 0.15 * ts.1);
                (
                    vec![at(0.3, y0), at(0.7, y0), at(0.7, y1), at(0.3, y1)],
                    None,
                )
            };
            let obj = doc.object(oid).expect("visible id resolves");
            let seed = obj
                .faces()
                .keys()
                .find(|&f| obj.face_contains_point(f, at(0.05, 0.05)))
                .expect("the face around the imprints");
            let plane = face_plane(doc, oid, seed);
            let faces_before = group_faces(doc.object(oid).expect("object"), &plane).len();
            // Earlier owned drawing the loop crosses joins the arrangement
            // (more faces), and a coincident duplicate of the object holding
            // the same imprints may take the new lines instead (either holds
            // them; `coincident_objects_keep_their_own_imprints` pins the
            // single-owner case), so the exact count is pinned only without
            // them.
            let clean = doc.object_owned_sketches(oid).is_empty()
                && doc
                    .drawable_objects_on_plane(plane, None)
                    .iter()
                    .all(|&o| o == oid)
                && !free_drawing_on(doc, plane);
            let result = draw_loop(doc, None, oid, seed, &loop_path, curve);
            match &result {
                Ok((report, _)) => {
                    assert!(
                        !clean || report.kept_as_sketch.is_empty(),
                        "step {step}: the bridging loop must land as topology: {report:?}"
                    );
                    // A cut in each imprint and two bridges: the face around
                    // the imprints and the two imprints become six faces.
                    let faces = group_faces(doc.object(oid).expect("object"), &plane).len();
                    if clean {
                        assert_eq!(
                            faces,
                            faces_before + 3,
                            "step {step}: a cut in each imprint and two bridges"
                        );
                    }
                }
                Err(e) => {
                    panic!("step {step}: a loop across two fresh imprints was refused: {e:?}")
                }
            }
        }
        DocOp::MultiRunMerge {
            obj_sel,
            face_sel,
            ts,
            top,
        } => {
            let Some((oid, frame)) = two_imprints(doc, *obj_sel, *face_sel, step) else {
                return Ok(true);
            };
            let at = |x: f64, y: f64| frame.0 + frame.1 * x + frame.2 * y;
            let (y0, y1) = (0.3 + 0.15 * ts.0, 0.55 + 0.15 * ts.1);
            let strip = vec![at(0.4, y0), at(0.6, y0), at(0.6, y1), at(0.4, y1)];
            let obj = doc.object(oid).expect("visible id resolves");
            let seed = obj
                .faces()
                .keys()
                .find(|&f| obj.face_contains_point(f, at(0.05, 0.05)))
                .expect("the face around the imprints");
            // Owned drawing the strip crosses, or a coincident duplicate of
            // the object holding the same imprints, changes where the strip's
            // lines land; the merge below is pinned only for the clean case.
            let plane = face_plane(doc, oid, seed);
            let clean = doc.object_owned_sketches(oid).is_empty()
                && doc
                    .drawable_objects_on_plane(plane, None)
                    .iter()
                    .all(|&o| o == oid)
                && !free_drawing_on(doc, plane);
            let drawn = draw_loop(doc, None, oid, seed, &strip, None);
            assert!(
                drawn.is_ok(),
                "step {step}: a strip flush between two fresh imprints was refused: {:?}",
                drawn.err()
            );
            if !clean {
                return Ok(true);
            }
            let y = if *top { y1 } else { y0 };
            let (p, q) = (at(0.4, y), at(0.6, y));
            let obj = doc.object(oid).expect("visible id resolves");
            let edge = obj
                .edges()
                .keys()
                .find(|&e| {
                    obj.edge_endpoints(e).is_some_and(|(a, b)| {
                        (a.approx_eq(p, 1e-9) && b.approx_eq(q, 1e-9))
                            || (a.approx_eq(q, 1e-9) && b.approx_eq(p, 1e-9))
                    })
                })
                .expect("the strip's line");
            let merged = doc.apply_object_op(
                oid,
                KernelOp::MergeFaces {
                    edge,
                    keep_vertices: Vec::new(),
                },
            );
            assert!(
                merged.is_ok(),
                "step {step}: deleting the strip's line (two runs) was refused: {:?}",
                merged.err()
            );
            let obj = doc.object(oid).expect("visible id resolves");
            let around = obj
                .faces()
                .keys()
                .find(|&f| obj.face_contains_point(f, at(0.05, 0.05)))
                .expect("the face around the imprints");
            assert_eq!(
                obj.faces()[around].inner_loops.len(),
                2,
                "step {step}: the hole split back in two"
            );
        }
        DocOp::CrossingLoop {
            obj_sel,
            face_sel,
            side,
            ts,
            frac,
            circle,
            from_inside,
        } => {
            let Some(oid) = nth(&editable_objects(doc), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible id resolves");
            let Some(face) = obj.faces().keys().nth(face_sel % obj.faces().len()) else {
                return Ok(true);
            };
            let normal = obj.faces()[face].plane.normal();
            let mut must_accept = false;
            if obj.faces()[face].inner_loops.is_empty() {
                // Only a hole-free rectangle gets the imprint (see
                // `HoleChord`): the loop below stays within a fifth of the
                // imprint's shortest side of the side it crosses, inside
                // both the imprint and the quarter-extent gap around it.
                let ring: Vec<Point3> = obj.loop_positions(obj.faces()[face].outer_loop).collect();
                let rectangle = ring.len() == 4
                    && (0..4).all(|i| {
                        let e0 = ring[(i + 1) % 4] - ring[i];
                        let e1 = ring[(i + 2) % 4] - ring[(i + 1) % 4];
                        e0.length() >= 1e-3 && e0.dot(e1).abs() <= 1e-9 * e0.length() * e1.length()
                    });
                if !rectangle {
                    return Ok(true);
                }
                let c = ring.iter().fold(Point3::new(0.0, 0.0, 0.0), |acc, p| {
                    Point3::new(acc.x + p.x / 4.0, acc.y + p.y / 4.0, acc.z + p.z / 4.0)
                });
                let loop_path: Vec<Point3> = ring.iter().map(|&p| c + (p - c) * 0.5).collect();
                let imprinted = doc.apply_object_op(
                    oid,
                    KernelOp::SplitFaceInner {
                        face,
                        loop_path,
                        restore: None,
                        curves: Vec::new(),
                        edge_attrs: Vec::new(),
                    },
                );
                assert!(
                    imprinted.is_ok(),
                    "step {step}: a centered half-size imprint on a rectangle was refused: {:?}",
                    imprinted.err()
                );
                must_accept = true;
            }
            let obj = doc.object(oid).expect("visible id resolves");
            let hole = obj.faces()[face].inner_loops[0];
            let hole_hes: Vec<_> = obj.loop_half_edges(hole).collect();
            let ring: Vec<Point3> = obj.loop_positions(hole).collect();
            let n = ring.len();
            let k = side % n;
            let (a, b) = (ring[k], ring[(k + 1) % n]);
            let shortest = (0..n)
                .map(|i| (ring[(i + 1) % n] - ring[i]).length())
                .fold(f64::INFINITY, f64::min);
            // Hole half-edges carry the face on their left.
            let (Ok(out), Ok(along)) = (normal.cross(b - a).normalized(), (b - a).normalized())
            else {
                return Ok(true);
            };
            let (t0, t1) = (0.1 + 0.8 * ts.0.min(ts.1), 0.1 + 0.8 * ts.0.max(ts.1));
            if t1 - t0 < 0.1 {
                return Ok(true);
            }
            let d = frac * 0.2 * shortest;
            let (loop_path, curve) = if *circle {
                let tm = (t0 + t1) / 2.0;
                let r = d.min(0.9 * tm.min(1.0 - tm) * (b - a).length());
                let m = a + (b - a) * tm;
                let ring: Vec<Point3> = (0..24)
                    .map(|i| {
                        let t = std::f64::consts::PI / 24.0
                            + std::f64::consts::TAU * f64::from(i) / 24.0;
                        m + along * (r * trig::cos(t)) + out * (r * trig::sin(t))
                    })
                    .collect();
                (
                    ring,
                    Some(kernel::CurveGeom {
                        center: m,
                        radius: r,
                    }),
                )
            } else {
                let (pa, pb) = (a + (b - a) * t0, a + (b - a) * t1);
                (
                    vec![pa - out * d, pb - out * d, pb + out * d, pa + out * d],
                    None,
                )
            };
            let seed = if *from_inside {
                // The imprint: the face across the hole's first edge.
                let Some(t) = obj.half_edges()[hole_hes[0]].twin else {
                    return Ok(true);
                };
                obj.loops()[obj.half_edges()[t].loop_id].face
            } else {
                face
            };
            let plane = face_plane(doc, oid, seed);
            let faces_before = group_faces(doc.object(oid).expect("object"), &plane).len();
            let clean = doc.object_owned_sketches(oid).is_empty()
                && doc
                    .drawable_objects_on_plane(plane, None)
                    .iter()
                    .all(|&o| o == oid)
                && !free_drawing_on(doc, plane);
            let result = draw_loop(doc, None, oid, seed, &loop_path, curve);
            assert!(
                !must_accept || result.is_ok(),
                "step {step}: a loop across a fresh imprint's side was refused: {:?}",
                result.as_ref().err()
            );
            if must_accept && let Ok((report, _)) = &result {
                assert!(
                    !clean || report.kept_as_sketch.is_empty(),
                    "step {step}: the crossing loop must land as topology: {report:?}"
                );
                // One cut on each side of the imprint's side: two new faces.
                let faces = group_faces(doc.object(oid).expect("object"), &plane).len();
                if clean {
                    assert_eq!(
                        faces,
                        faces_before + 2,
                        "step {step}: one cut on each side of the imprint's side"
                    );
                }
            }
        }
        DocOp::MergeCoplanar {
            obj_sel,
            edge_sel,
            from_features,
        } => {
            // The erase must succeed: an object no lock freezes, with the
            // frozen ones on its plane left out of the draft (OW-1).
            let Some(oid) = nth(&editable_objects(doc), *obj_sel) else {
                return Ok(true);
            };
            if *from_features {
                // Every drawing unit made only of this object's face
                // topology, over every plane it carries drawing on.
                let mut candidates = Vec::new();
                for plane in doc.object_drawing_planes(oid) {
                    let objs = {
                        let mut v = doc.drawable_objects_on_plane(plane, None);
                        v.retain(|&o| doc.node_frozen(NodeId::Object(o)).is_none());
                        if !v.contains(&oid) {
                            v.push(oid);
                        }
                        v
                    };
                    let Ok(pu) = doc.plane_units(plane, None, &objs) else {
                        continue;
                    };
                    for u in pu.units {
                        if u.edges
                            .iter()
                            .all(|e| e.store == kernel::DraftStore::Topology(oid))
                        {
                            candidates.push((plane, objs.clone(), u));
                        }
                    }
                }
                if candidates.is_empty() {
                    return Ok(true);
                }
                let (plane, objs, unit) = candidates[*edge_sel % candidates.len()].clone();
                let result = doc.draft(plane, None, &objs, "Fuzz erase unit", |sk| {
                    for e in &unit.edges {
                        let id = sk
                            .edge_at_positions(e.a, e.b)
                            .expect("a unit edge in the lift");
                        sk.remove_edge(id)?;
                    }
                    Ok(())
                });
                assert!(
                    result.is_ok(),
                    "step {step}: a topology drawing unit did not erase: {:?}",
                    result.as_ref().err()
                );
                let obj = doc.object(oid).expect("object");
                assert!(
                    no_pinch(obj, &plane),
                    "step {step}: an erase committed a loop visiting a vertex twice"
                );
                return Ok(true);
            }
            let obj = doc.object(oid).expect("visible id resolves");
            let candidates: Vec<kernel::EdgeId> = {
                obj.edges()
                    .iter()
                    .filter_map(|(eid, e)| {
                        let t = e.twin_half_edge?;
                        let la = obj.half_edges()[e.half_edge].loop_id;
                        let lb = obj.half_edges()[t].loop_id;
                        let (fa, fb) = (obj.loops()[la].face, obj.loops()[lb].face);
                        let coplanar = obj.faces()[fa]
                            .plane
                            .normal()
                            .dot(obj.faces()[fb].plane.normal())
                            > 0.999;
                        (fa != fb && coplanar).then_some(eid)
                    })
                    .collect()
            };
            let Some(edge) = nth(&candidates, *edge_sel) else {
                return Ok(true);
            };
            let result = doc.apply_object_op(
                oid,
                KernelOp::MergeFaces {
                    edge,
                    keep_vertices: Vec::new(),
                },
            );
            // Refusals (an imprint's whole outline, faces that would pinch)
            // are typed answers. A committed merge never pinches its face.
            if let Ok((kernel::KernelOpReport::FaceMerge(r), _)) = &result {
                let obj = doc.object(oid).expect("object");
                let face = &obj.faces()[r.merged_face];
                for l in std::iter::once(face.outer_loop).chain(face.inner_loops.iter().copied()) {
                    let vs: Vec<_> = obj
                        .loop_half_edges(l)
                        .map(|h| obj.half_edges()[h].origin)
                        .collect();
                    assert!(
                        (0..vs.len()).all(|i| !vs[i + 1..].contains(&vs[i])),
                        "step {step}: a merge committed a loop visiting a vertex twice"
                    );
                }
            }
        }
        DocOp::Boolean { kind, a_sel, b_sel } => {
            let ids = doc.visible_object_ids();
            if ids.len() < 2 {
                return Ok(true);
            }
            // Two DISTINCT islands: b is a nonzero cyclic step from a.
            let ia = a_sel % ids.len();
            let ib = (ia + 1 + b_sel % (ids.len() - 1)) % ids.len();
            let (a, b) = (ids[ia], ids[ib]);
            let op = match kind {
                0 => BooleanOp::Union,
                1 => BooleanOp::Subtract,
                _ => BooleanOp::Intersect,
            };
            let _ = doc.boolean(op, a, b);
        }
        DocOp::Translate { obj_sel, offset } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let t = Transform::translation(Vec3::new(offset.0, offset.1, offset.2));
            let _ = doc.transform_object(oid, &t);
        }
        DocOp::Duplicate { obj_sel, offset } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let t = Transform::translation(Vec3::new(offset.0, offset.1, offset.2));
            let _ = doc.duplicate_node(NodeId::Object(oid), &t, kernel::LinkPolicy::Independent);
        }
        DocOp::DuplicateLinked { obj_sel, offset } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let t = Transform::translation(Vec3::new(offset.0, offset.1, offset.2));
            let _ = doc.duplicate_node(NodeId::Object(oid), &t, kernel::LinkPolicy::Linked);
        }
        DocOp::OwnSketch {
            obj_sel,
            face_sel,
            turn,
        } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let Some(tri) = interior_triangle(doc.object(oid).expect("visible"), *face_sel, *turn)
            else {
                return Ok(true);
            };
            let Ok(plane) = Plane::from_point_normal(tri.1, tri.2) else {
                return Ok(true);
            };
            let sid = doc.add_sketch(plane);
            if doc.begin_sketch_gesture(sid).is_err() {
                return Ok(true);
            }
            let mut ok = true;
            {
                let sk = doc.sketch_mut(sid).expect("just created");
                for k in 0..3 {
                    if sk.add_segment(tri.0[k], tri.0[(k + 1) % 3]).is_err() {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                let _ = doc.end_sketch_gesture(sid);
                let _ = doc.set_sketch_object_owner(sid, Some(oid));
            } else {
                doc.cancel_sketch_gesture();
            }
        }
        DocOp::NonUniformScale { obj_sel, factors } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let t = Transform::scale(Vec3::new(factors.0, factors.1, factors.2));
            let _ = doc.transform_object(oid, &t);
        }
        DocOp::Reshape { obj_sel, scale } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let _ = doc.reshape_scale_for_test(oid, *scale);
        }
        DocOp::Blend {
            obj_sel,
            pick,
            radius_frac,
            logical,
        } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible object");
            let Some(edge) = nth(&obj.sharp_edges(), *pick) else {
                return Ok(true);
            };
            let (a, b) = obj.edge_endpoints(edge).expect("live edge");
            let shortest = obj
                .edges()
                .keys()
                .filter_map(|e| obj.edge_endpoints(e))
                .filter(|(p, q)| {
                    [*p, *q]
                        .iter()
                        .any(|x| x.approx_eq(a, 1e-12) || x.approx_eq(b, 1e-12))
                })
                .map(|(p, q)| (q - p).length())
                .fold(f64::INFINITY, f64::min);
            let edges = if *logical {
                obj.logical_edge(edge, true)
            } else {
                vec![edge]
            };
            let spec = kernel::BlendSpec {
                pick: None,
                edges,
                profile: kernel::BlendProfile::Round {
                    radius: radius_frac * 0.3 * shortest,
                    segments: 4,
                },
                primary: None,
                corners: kernel::CornerStyle::Default,
                stops: None,
                handles: Vec::new(),
            };
            // A typed refusal is fine; `BlendDegenerate` is the engine
            // building a patch that did not stitch, and is a defect.
            if let Err(e) = doc.blend_edges(oid, &spec) {
                assert!(
                    !matches!(e, DocumentError::Blend(kernel::BlendError::BlendDegenerate)),
                    "step {step}: the blend built invalid topology: {e:?}"
                );
            }
        }
        DocOp::ChamferUneven { obj_sel, chamfer } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            if let Err(e) = blend_ops::apply_uneven_chamfer(doc, oid, chamfer) {
                panic!("step {step}: {e}");
            }
        }
        DocOp::ResizeUneven {
            obj_sel,
            pick,
            factor,
            ratio,
            flip,
        } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            if let Err(e) = blend_ops::apply_resize_uneven(doc, oid, *pick, *factor, *ratio, *flip)
            {
                panic!("step {step}: {e}");
            }
        }
        DocOp::RemoveBlend { obj_sel, pick } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let Ok(feats) = doc.blend_features(oid) else {
                return Ok(true);
            };
            let Some(f) = (!feats.is_empty()).then(|| feats[*pick % feats.len()].clone()) else {
                return Ok(true);
            };
            let _ = doc.remove_blend(oid, f.id);
        }
        DocOp::ResizeBlend {
            obj_sel,
            pick,
            factor,
        } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let Ok(feats) = doc.blend_features(oid) else {
                return Ok(true);
            };
            let Some(f) = (!feats.is_empty()).then(|| feats[*pick % feats.len()].clone()) else {
                return Ok(true);
            };
            if let (Some(size), true) = (f.size, f.intact) {
                let profile = match f.kind {
                    kernel::BlendKind::Chamfer => kernel::BlendProfile::Chamfer {
                        setback_a: size * factor,
                        setback_b: size * factor,
                    },
                    _ => kernel::BlendProfile::Round {
                        radius: size * factor,
                        segments: 4,
                    },
                };
                let _ = doc.resize_blend(oid, f.id, &profile);
            }
        }
        DocOp::Deform {
            obj_sel,
            mode,
            amount_frac,
        } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible object");
            let (mut lo, mut hi) = (
                Vec3::new(f64::MAX, f64::MAX, f64::MAX),
                Vec3::new(f64::MIN, f64::MIN, f64::MIN),
            );
            for v in obj.vertices().values() {
                let p = v.position.to_vec();
                lo = Vec3::new(lo.x.min(p.x), lo.y.min(p.y), lo.z.min(p.z));
                hi = Vec3::new(hi.x.max(p.x), hi.y.max(p.y), hi.z.max(p.z));
            }
            let length = hi.z - lo.z;
            if length <= 1e-6 {
                return Ok(true);
            }
            let frame = kernel::deform::DeformFrame {
                origin: Point3::new(0.5 * (lo.x + hi.x), 0.5 * (lo.y + hi.y), lo.z),
                axis: Vec3::new(0.0, 0.0, 1.0),
                u: Vec3::new(1.0, 0.0, 0.0),
                length,
            };
            let spec = match mode {
                0 => kernel::deform::DeformSpec::Twist {
                    frame,
                    angle: amount_frac * std::f64::consts::FRAC_PI_2,
                    stations: None,
                },
                1 => kernel::deform::DeformSpec::Bend {
                    frame,
                    angle: amount_frac * std::f64::consts::FRAC_PI_3,
                    stations: None,
                },
                _ => kernel::deform::DeformSpec::Taper {
                    frame,
                    ratio: 1.0 - amount_frac / 2.0,
                    stations: None,
                },
            };
            let _ = doc.deform(oid, &spec);
        }
        DocOp::Delete { node_sel } => {
            let Some(node) = nth(&doc.top_level_nodes(), *node_sel) else {
                return Ok(true);
            };
            let _ = doc.delete_node(node);
        }
        DocOp::Lock { node_sel, locked } => {
            let Some(node) = nth(&lock_oracle::all_live_nodes(doc), *node_sel) else {
                return Ok(true);
            };
            let before = doc.state_hash();
            if doc.set_nodes_locked(&[node], *locked).is_err() {
                prop_assert_eq!(
                    doc.state_hash(),
                    before,
                    "a refused lock changed the document"
                );
            }
        }
        DocOp::UnlockAll => {
            let _ = doc.unlock_all();
        }
        DocOp::JoinLinked { set_sel, obj_sel } => {
            let sets: Vec<kernel::InstanceId> = doc
                .instance_ids()
                .into_iter()
                .filter(|&i| doc.instance_def(i).is_some_and(|d| doc.is_linked_set(d)))
                .collect();
            let (Some(set), Some(joiner)) = (
                nth(&sets, *set_sel),
                nth(&doc.visible_object_ids(), *obj_sel),
            ) else {
                return Ok(true);
            };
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
                return Ok(true);
            };
            let before = doc.state_hash();
            if doc
                .join_linked(set, joiner, Transform::translation(w - m))
                .is_err()
            {
                prop_assert_eq!(
                    doc.state_hash(),
                    before,
                    "a refused join changed the document"
                );
            }
        }
        DocOp::Group { count } => {
            let nodes = doc.top_level_nodes();
            if nodes.len() < 2 {
                return Ok(true);
            }
            let members: Vec<NodeId> = nodes.into_iter().take(*count).collect();
            let _ = doc.group_nodes(&members);
        }
        DocOp::Ungroup { group_sel } => {
            let Some(gid) = nth(&doc.group_ids(), *group_sel) else {
                return Ok(true);
            };
            let _ = doc.ungroup(gid);
        }
        DocOp::MakeComponent { node_sel } => {
            let Some(node) = nth(&doc.top_level_nodes(), *node_sel) else {
                return Ok(true);
            };
            let _ = doc.make_component(&[node]);
        }
        DocOp::PlaceInstance {
            comp_sel,
            axis,
            angle,
            scale,
            offset,
        } => {
            let Some(cid) = nth(&doc.component_ids(), *comp_sel) else {
                return Ok(true);
            };
            let Ok(rotate) = Transform::rotation(Vec3::new(axis.0, axis.1, axis.2), *angle) else {
                return Ok(true);
            };
            let t = rotate
                .then(&Transform::scale(*scale))
                .then(&Transform::translation(Vec3::new(
                    offset.0, offset.1, offset.2,
                )));
            let _ = doc.place_instance(cid, t);
        }
        DocOp::ExplodeInstance { inst_sel } => {
            let Some(iid) = nth(&doc.instance_ids(), *inst_sel) else {
                return Ok(true);
            };
            let _ = doc.explode_instance(iid);
        }
        DocOp::DefOp {
            comp_sel,
            member_sel,
            face_sel,
            distance,
        } => {
            let Some(cid) = nth(&doc.component_ids(), *comp_sel) else {
                return Ok(true);
            };
            // A member id can be hidden — an undone `DrawAndExtrudeInInstance`
            // birth, or a `DeleteDefMember` — while staying listed (phase K1);
            // select only among the LIVE ones.
            let live: Vec<ObjectId> = doc
                .def_members(cid)
                .expect("live component resolves")
                .into_iter()
                .filter(|&o| doc.object(o).is_some())
                .collect();
            let Some(oid) = nth(&live, *member_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("member id resolves");
            let Some(face) = obj.faces().keys().nth(face_sel % obj.faces().len()) else {
                return Ok(true);
            };
            let _ = doc.apply_def_op(
                cid,
                oid,
                KernelOp::PushPull {
                    face,
                    distance: *distance,
                },
            );
        }
        DocOp::DrawAndExtrudeInInstance { inst_sel, distance } => {
            let Some(iid) = nth(&doc.instance_ids(), *inst_sel) else {
                return Ok(true);
            };
            let Some(pose) = doc.instance_pose(iid) else {
                return Ok(true);
            };
            let ground =
                Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
                    .expect("unit normal");
            let Ok((sid, _)) = doc.begin_sketch_on_plane_in_instance(iid, ground) else {
                return Ok(true);
            };
            let Ok(pose_inv) = pose.inverse() else {
                return Ok(true);
            };
            let corners = [
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
            ]
            .map(|p| pose_inv.apply_point(p));
            {
                let sk = doc.sketch_mut(sid).expect("just created");
                for k in 0..4 {
                    if sk.add_segment(corners[k], corners[(k + 1) % 4]).is_err() {
                        return Ok(true);
                    }
                }
            }
            let Some(region) = doc.sketch(sid).and_then(|s| s.regions().keys().next()) else {
                return Ok(true);
            };
            let _ = doc.extrude_region_in_instance(iid, sid, region, *distance);
        }
        DocOp::DrawInInstance { inst_sel } => {
            let Some(iid) = nth(&doc.instance_ids(), *inst_sel) else {
                return Ok(true);
            };
            let Some(pose) = doc.instance_pose(iid) else {
                return Ok(true);
            };
            let ground =
                Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
                    .expect("unit normal");
            let Ok((sid, _)) = doc.begin_sketch_on_plane_in_instance(iid, ground) else {
                return Ok(true);
            };
            let Ok(pose_inv) = pose.inverse() else {
                return Ok(true);
            };
            let corners = [
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(1.0, 0.0, 0.0),
                Point3::new(1.0, 1.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
            ]
            .map(|p| pose_inv.apply_point(p));
            if doc.begin_sketch_gesture(sid).is_err() {
                return Ok(true);
            }
            let mut ok = true;
            {
                let sk = doc.sketch_mut(sid).expect("just created");
                for k in 0..4 {
                    if sk.add_segment(corners[k], corners[(k + 1) % 4]).is_err() {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                let _ = doc.end_sketch_gesture(sid);
            } else {
                // Leave no half-drawn, ungestured debris behind.
                doc.cancel_sketch_gesture();
            }
        }
        DocOp::DeleteDefMember {
            comp_sel,
            member_sel,
        } => {
            let Some(cid) = nth(&doc.component_ids(), *comp_sel) else {
                return Ok(true);
            };
            let live: Vec<ObjectId> = doc
                .def_members(cid)
                .expect("live component resolves")
                .into_iter()
                .filter(|&o| doc.object(o).is_some())
                .collect();
            let Some(oid) = nth(&live, *member_sel) else {
                return Ok(true);
            };
            let _ = doc.delete_def_member(cid, oid);
        }
        DocOp::MakeUnique { inst_sel } => {
            let Some(iid) = nth(&doc.instance_ids(), *inst_sel) else {
                return Ok(true);
            };
            let _ = doc.make_unique(iid);
        }
        DocOp::AddGuideLine { origin, direction } => {
            let origin = Point3::new(origin.0, origin.1, origin.2);
            let direction = Vec3::new(direction.0, direction.1, direction.2);
            let _ = doc.add_guide_line(origin, direction);
        }
        DocOp::MoveGuide {
            guide_sel,
            axis,
            angle,
            offset,
        } => {
            let Some(gid) = nth(&doc.guide_ids(), *guide_sel) else {
                return Ok(true);
            };
            let Ok(rot) = Transform::rotation(Vec3::new(axis.0, axis.1, axis.2), *angle) else {
                return Ok(true);
            };
            let pose = rot.then(&Transform::translation(Vec3::new(
                offset.0, offset.1, offset.2,
            )));
            let _ = doc.transform_guide(gid, &pose);
        }
        DocOp::CopyGuide {
            guide_sel,
            offset,
            count,
        } => {
            let Some(gid) = nth(&doc.guide_ids(), *guide_sel) else {
                return Ok(true);
            };
            let step = Transform::translation(Vec3::new(offset.0, offset.1, offset.2));
            let count = std::num::NonZeroU32::new(*count).expect("strategy draws 1..4");
            let _ = doc.duplicate_guide_array(gid, &step, count);
        }
        DocOp::BooleanInComponent {
            comp_sel,
            kind,
            a_sel,
            b_sel,
        } => {
            let Some(cid) = nth(&doc.component_ids(), *comp_sel) else {
                return Ok(true);
            };
            let live: Vec<ObjectId> = doc
                .def_members(cid)
                .expect("live component resolves")
                .into_iter()
                .filter(|&o| doc.object(o).is_some())
                .collect();
            let (Some(a), Some(b)) = (nth(&live, *a_sel), nth(&live, *b_sel)) else {
                return Ok(true);
            };
            let op = match kind {
                0 => BooleanOp::Union,
                1 => BooleanOp::Subtract,
                _ => BooleanOp::Intersect,
            };
            let _ = doc.boolean_in_component(cid, a, b, op);
        }
        DocOp::SliceDefMember {
            inst_sel,
            member_sel,
            origin,
            direction,
        } => {
            let Some(iid) = nth(&doc.instance_ids(), *inst_sel) else {
                return Ok(true);
            };
            let Some(cid) = doc.instance_def(iid) else {
                return Ok(true);
            };
            let live: Vec<ObjectId> = doc
                .def_members(cid)
                .expect("live component resolves")
                .into_iter()
                .filter(|&o| doc.object(o).is_some())
                .collect();
            let Some(oid) = nth(&live, *member_sel) else {
                return Ok(true);
            };
            let point = Point3::new(origin.0, origin.1, origin.2);
            let normal = Vec3::new(direction.0, direction.1, direction.2);
            let Ok(plane) = Plane::from_point_normal(point, normal) else {
                return Ok(true);
            };
            let _ = doc.slice_def_member(iid, oid, &plane);
        }
        DocOp::TransformDefMember {
            inst_sel,
            member_sel,
            axis,
            angle,
            scale,
            offset,
        } => {
            let Some(iid) = nth(&doc.instance_ids(), *inst_sel) else {
                return Ok(true);
            };
            let Some(cid) = doc.instance_def(iid) else {
                return Ok(true);
            };
            let live: Vec<ObjectId> = doc
                .def_members(cid)
                .expect("live component resolves")
                .into_iter()
                .filter(|&o| doc.object(o).is_some())
                .collect();
            let Some(oid) = nth(&live, *member_sel) else {
                return Ok(true);
            };
            let Ok(rotate) = Transform::rotation(Vec3::new(axis.0, axis.1, axis.2), *angle) else {
                return Ok(true);
            };
            let t = rotate
                .then(&Transform::scale(*scale))
                .then(&Transform::translation(Vec3::new(
                    offset.0, offset.1, offset.2,
                )));
            let _ = doc.transform_def_member(iid, oid, &t);
        }
        DocOp::FollowMeAroundMemberFaceInInstance {
            inst_sel,
            member_sel,
            face_sel,
            stop_len,
        } => {
            let Some(iid) = nth(&doc.instance_ids(), *inst_sel) else {
                return Ok(true);
            };
            let Some(cid) = doc.instance_def(iid) else {
                return Ok(true);
            };
            let live: Vec<ObjectId> = doc
                .def_members(cid)
                .expect("live component resolves")
                .into_iter()
                .filter(|&o| doc.object(o).is_some())
                .collect();
            let Some(path_obj) = nth(&live, *member_sel) else {
                return Ok(true);
            };
            let obj = doc.object(path_obj).expect("member id resolves");
            let Some(face) = obj.faces().keys().nth(face_sel % obj.faces().len()) else {
                return Ok(true);
            };
            // A small fixed profile on a vertical plane through the instance
            // (the same shape `DrawAndExtrudeInInstance` draws, reused here
            // as a Follow Me profile rather than a straight extrusion).
            let plane = Plane::from_polygon(&[
                Point3::new(0.0, 0.0, 0.0),
                Point3::new(0.0, 1.0, 0.0),
                Point3::new(0.0, 0.0, 1.0),
            ])
            .expect("unit normal");
            let Ok((sid, _)) = doc.begin_sketch_on_plane_in_instance(iid, plane) else {
                return Ok(true);
            };
            let corners = [
                Point3::new(0.0, -0.3, -0.3),
                Point3::new(0.0, 0.3, -0.3),
                Point3::new(0.0, 0.3, 0.3),
                Point3::new(0.0, -0.3, 0.3),
            ];
            {
                let sk = doc.sketch_mut(sid).expect("just created");
                for k in 0..4 {
                    if sk.add_segment(corners[k], corners[(k + 1) % 4]).is_err() {
                        return Ok(true);
                    }
                }
            }
            let Some(region) = doc.sketch(sid).and_then(|s| s.regions().keys().next()) else {
                return Ok(true);
            };
            let path = kernel::FollowMePath::FaceLoop {
                object: path_obj,
                face,
            };
            let _ = doc.follow_me_in_instance(iid, sid, region, &path, *stop_len);
        }
        DocOp::FollowAlongSketch { .. }
        | DocOp::FollowAroundFace { .. }
        | DocOp::FollowFromFace { .. }
        | DocOp::ExtrudeFaceAsNew { .. } => {
            apply_follow_op(doc, op)?;
        }
        DocOp::PlaceText { x, y, depth } => {
            let _ = place_glyph(doc, *x, *y, *depth);
        }
        DocOp::Rescale { factor } => {
            // Always a valid (finite, positive) factor by construction
            // (`arb_doc_op`'s `0.2..5.0` range), so the only refusal is the
            // lock's: a whole-document rescale is refused exactly while
            // something is locked (OW-1, D1 decision 7), with the document
            // untouched.
            let before = doc.state_hash();
            // Newer data freezes too: a rescale is refused while any
            // read-only node or definition exists (future-proof-files
            // section 5).
            let locked = anything_locked(doc) || anything_newer_frozen(doc);
            match doc.rescale_document(*factor) {
                Ok(_) => prop_assert!(!locked, "a rescale ran while something is locked"),
                Err(DocumentError::LockedNode { .. } | DocumentError::NewerNode { .. }) => {
                    prop_assert!(locked, "a rescale refused LockedNode with nothing locked");
                    prop_assert_eq!(
                        doc.state_hash(),
                        before,
                        "a refused rescale changed the document"
                    );
                }
                Err(e) => panic!("rescale refused a valid factor: {e:?}"),
            }
        }
        DocOp::RebaseDefinition {
            comp_sel,
            origin,
            axis,
            angle,
        } => {
            let Some(cid) = nth(&doc.component_ids(), *comp_sel) else {
                return Ok(true);
            };
            let unit_axis = Vec3::new(axis.0, axis.1, axis.2)
                .normalized()
                .unwrap_or(Vec3::new(0.0, 0.0, 1.0));
            let rot = Transform::rotation(unit_axis, *angle)
                .expect("a unit axis rotation is never singular");
            let x = rot.apply_vector(Vec3::new(1.0, 0.0, 0.0));
            let y = rot.apply_vector(Vec3::new(0.0, 1.0, 0.0));
            let o = Point3::new(origin.0, origin.1, origin.2);
            let before = doc.state_hash();
            let frozen = doc.def_frozen(cid).is_some() || def_subtree_frozen(doc, cid);
            match doc.rebase_definition(cid, o, x, y) {
                Ok(_)
                | Err(DocumentError::RebaseDuringSession)
                | Err(DocumentError::UnknownComponent) => {}
                // A rebase rewrites every member's definition-local
                // geometry: an edit to the shape, refused while its
                // contents or any member in them is frozen (OW-1), with
                // the document untouched.
                Err(DocumentError::LockedNode { .. } | DocumentError::NewerNode { .. }) => {
                    prop_assert!(frozen, "a rebase refused LockedNode on a free shape");
                    prop_assert_eq!(
                        doc.state_hash(),
                        before,
                        "a refused rebase changed the document"
                    );
                }
                Err(e) => panic!("a rotated frame refused: {e:?}"),
            }
        }
        DocOp::FlipInstance { inst_sel, axis } => {
            let Some(iid) = nth(&doc.instance_ids(), *inst_sel) else {
                return Ok(true);
            };
            let axis = match axis % 3 {
                0 => kernel::Axis::X,
                1 => kernel::Axis::Y,
                _ => kernel::Axis::Z,
            };
            let _ = doc.flip_instance(iid, axis);
        }
        DocOp::SetAxes {
            origin,
            axis,
            angle,
        } => {
            // A pure rotation's image of the identity basis is always
            // orthonormal and right-handed, so this can never refuse
            // (unlike `Rescale`, no arithmetic guard is needed at all).
            let raw_axis = Vec3::new(axis.0, axis.1, axis.2);
            let unit_axis = raw_axis.normalized().unwrap_or(Vec3::new(0.0, 0.0, 1.0));
            let rot = Transform::rotation(unit_axis, *angle)
                .expect("a unit axis rotation is never singular");
            let x = rot.apply_vector(Vec3::new(1.0, 0.0, 0.0));
            let y = rot.apply_vector(Vec3::new(0.0, 1.0, 0.0));
            let o = Point3::new(origin.0, origin.1, origin.2);
            doc.set_axes(o, x, y)
                .expect("a rotated identity basis is always a valid axes frame");
        }
        DocOp::AddLinearDimension {
            obj_sel,
            v_a,
            v_b,
            offset,
        } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible id resolves");
            let (points, _) = obj.to_polygons();
            if points.len() < 2 {
                return Ok(true);
            }
            let pa = points[v_a % points.len()];
            let pb = points[v_b % points.len()];
            let plane =
                Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
                    .expect("unit normal");
            let _ = doc.add_linear_dimension(
                Anchor {
                    node: Some(NodeId::Object(oid)),
                    point: pa,
                },
                Anchor {
                    node: Some(NodeId::Object(oid)),
                    point: pb,
                },
                Vec3::new(offset.0, offset.1, offset.2),
                plane,
                None,
            );
        }
        DocOp::AddRadialDimension {
            obj_sel,
            v_sel,
            radius,
            leader,
        } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible id resolves");
            let (points, _) = obj.to_polygons();
            if points.is_empty() {
                return Ok(true);
            }
            // The kernel never cross-validates a captured curve against the
            // object's actual geometry (`Document::add_radial_dimension`'s
            // doc comment) — reuse the anchor point as the synthetic
            // circle's center so every field stays finite and the radius
            // stays positive.
            let anchor_point = points[v_sel % points.len()];
            let plane =
                Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
                    .expect("unit normal");
            let curve = CapturedCurve {
                center: anchor_point,
                radius: *radius,
                plane,
            };
            let _ = doc.add_radial_dimension(
                Anchor {
                    node: Some(NodeId::Object(oid)),
                    point: anchor_point,
                },
                RadialKind::Radius,
                curve,
                Vec3::new(leader.0, leader.1, leader.2),
                None,
            );
        }
        DocOp::AddLeaderText { p } => {
            let _ = doc.add_leader_text(
                Anchor {
                    node: None,
                    point: Point3::new(p.0, p.1, p.2),
                },
                Vec3::ZERO,
                "note".to_string(),
            );
        }
        DocOp::DeleteAnnotation { ann_sel } => {
            let Some(id) = nth(&doc.annotation_ids(), *ann_sel) else {
                return Ok(true);
            };
            let _ = doc.delete_annotation(id);
        }
        DocOp::UpdateAnnotationText { ann_sel, text } => {
            let Some(id) = nth(&doc.annotation_ids(), *ann_sel) else {
                return Ok(true);
            };
            let Some(current) = doc.annotation(id).cloned() else {
                return Ok(true);
            };
            let updated = match current {
                Annotation::LinearDimension {
                    a,
                    b,
                    offset,
                    plane,
                    ..
                } => Annotation::LinearDimension {
                    a,
                    b,
                    offset,
                    plane,
                    text_override: Some(text.clone()),
                },
                Annotation::RadialDimension {
                    anchor,
                    kind,
                    curve,
                    leader_dir,
                    ..
                } => Annotation::RadialDimension {
                    anchor,
                    kind,
                    curve,
                    leader_dir,
                    text_override: Some(text.clone()),
                },
                Annotation::LeaderText { anchor, offset, .. } => Annotation::LeaderText {
                    anchor,
                    offset,
                    text: text.clone(),
                },
            };
            let _ = doc.update_annotation(id, updated);
        }
        DocOp::PaintFace {
            obj_sel,
            face_sel,
            mat_sel,
        } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible id resolves");
            let Some(face) = obj.faces().keys().nth(face_sel % obj.faces().len()) else {
                return Ok(true);
            };
            let _ = doc.paint_face(oid, face, pick_material(materials, *mat_sel));
        }
        DocOp::SetObjectMaterial { obj_sel, mat_sel } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let _ = doc.set_object_material(oid, pick_material(materials, *mat_sel));
        }
        DocOp::ReplaceMaterial {
            object_scope,
            obj_sel,
            from_sel,
            to_sel,
        } => {
            let scope = if *object_scope {
                let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                    return Ok(true);
                };
                MaterialScope::Object(oid)
            } else {
                MaterialScope::Document
            };
            let from = pick_material(materials, *from_sel);
            let to = pick_material(materials, *to_sel);
            let before = snapshot_materials(doc);
            if doc.replace_material(scope, from, to).is_ok() {
                let after = snapshot_materials(doc);
                // A no-op (from == to, or nothing matched `from`) pushes no
                // undo entry — nothing to round-trip. Otherwise, one local
                // undo/redo bracketing THIS call (nothing else runs in
                // between) must restore/reproduce the snapshot exactly —
                // the atomic-undo contract, fuzzed against random document
                // states/scopes/materials on top of the targeted
                // `document_specs.rs` unit specs.
                // The probe runs on a clone so the live history is left
                // alone: an undo on the document itself would disturb an
                // open compound and have its end refused every time.
                if after != before {
                    let mut probe = doc.clone();
                    let doc = &mut probe;
                    doc.undo().map_err(|e| {
                        TestCaseError::fail(format!(
                            "step {step}: replace_material's own undo failed: {e}"
                        ))
                    })?;
                    if snapshot_materials(doc) != before {
                        return Err(TestCaseError::fail(format!(
                            "step {step}: replace_material undo did not restore the prior \
                             material state exactly"
                        )));
                    }
                    doc.redo().map_err(|e| {
                        TestCaseError::fail(format!(
                            "step {step}: replace_material's own redo failed: {e}"
                        ))
                    })?;
                    if snapshot_materials(doc) != after {
                        return Err(TestCaseError::fail(format!(
                            "step {step}: replace_material redo did not reproduce the \
                             post-op material state exactly"
                        )));
                    }
                }
            }
        }
        DocOp::SetFaceUvFrame {
            obj_sel,
            face_sel,
            frame_sel,
        } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible id resolves");
            let Some(face) = obj.faces().keys().nth(face_sel % obj.faces().len()) else {
                return Ok(true);
            };
            let _ = doc.set_face_uv_frame(oid, face, pick_uv_frame(*frame_sel));
        }
        DocOp::ElementAttr {
            obj_sel,
            elem_sel,
            edge,
            op_sel,
        } => {
            let Some(oid) = nth(&doc.visible_object_ids(), *obj_sel) else {
                return Ok(true);
            };
            let obj = doc.object(oid).expect("visible id resolves");
            const NS: &str = "com.example.fuzz";
            let key = ["a", "b"][op_sel % 2];
            let value = if op_sel % 7 == 0 {
                kernel::AttrValue::List(vec![
                    kernel::AttrValue::Float(0.5),
                    kernel::AttrValue::Text("x".into()),
                ])
            } else {
                kernel::AttrValue::Int((op_sel % 3) as i64)
            };
            let (nf, ne) = (obj.faces().len(), obj.edges().len());
            let face = obj.faces().keys().nth(elem_sel % nf.max(1));
            let e = obj.edges().keys().nth(elem_sel % ne.max(1));
            let result = match (*edge, op_sel % 4) {
                (false, 0 | 1) => face.map(|f| doc.face_attr_set(oid, f, NS, key, value)),
                (false, 2) => face.map(|f| doc.face_attr_delete(oid, f, NS, Some(key))),
                (false, _) => face.map(|f| doc.face_attr_delete(oid, f, NS, None)),
                (true, 0 | 1) => e.map(|x| doc.edge_attr_set(oid, x, NS, key, value)),
                (true, 2) => e.map(|x| doc.edge_attr_delete(oid, x, NS, Some(key))),
                (true, _) => e.map(|x| doc.edge_attr_delete(oid, x, NS, None)),
            };
            let frozen = doc.node_frozen(NodeId::Object(oid)).is_some();
            match result {
                None | Some(Ok(_)) | Some(Err(DocumentError::UnknownAttr)) => {}
                // A frozen object's dictionaries are part of it (OW-1).
                Some(Err(DocumentError::LockedNode { .. } | DocumentError::NewerNode { .. }))
                    if frozen => {}
                Some(Err(e)) => {
                    return Err(TestCaseError::fail(format!(
                        "step {step}: an attribute write on a live element refused: {e}"
                    )));
                }
            }
        }
        DocOp::RenameMaterial { mat_sel, name } => {
            if let Some(mid) = pick_material(materials, *mat_sel) {
                let _ = doc.set_material_name(mid, name.clone());
            }
        }
        DocOp::DeleteMaterial { mat_sel } => {
            if let Some(mid) = pick_material(materials, *mat_sel) {
                let _ = doc.delete_material(mid);
            }
        }
        DocOp::DeleteDefinition { comp_sel } => {
            let Some(cid) = nth(&doc.component_ids(), *comp_sel) else {
                return Ok(true);
            };
            let _ = doc.delete_definition(cid);
        }
        DocOp::PurgeUnused => {
            let _ = doc.purge_unused();
        }
        DocOp::Reparent {
            node_sel,
            group_sel,
            to_top,
        } => {
            // Any live world node, top-level or nested: a group's members
            // are reachable through `group_members`, so pick from the union.
            let mut nodes: Vec<NodeId> = doc.top_level_nodes();
            for g in doc.group_ids() {
                if let Some(members) = doc.group_members(g) {
                    nodes.extend(members);
                }
            }
            let Some(node) = nth(&nodes, *node_sel) else {
                return Ok(true);
            };
            let parent = if *to_top {
                None
            } else {
                nth(&doc.group_ids(), *group_sel)
            };
            let _ = doc.reparent_nodes(&[node], parent);
        }
        DocOp::DrawRectOnGround { x, y, w, h } => {
            let (x0, y0) = (f64::from(*x) * 0.5, f64::from(*y) * 0.5);
            let (x1, y1) = (x0 + f64::from(*w) * 0.5, y0 + f64::from(*h) * 0.5);
            let c = [
                Point3::new(x0, y0, 0.0),
                Point3::new(x1, y0, 0.0),
                Point3::new(x1, y1, 0.0),
                Point3::new(x0, y1, 0.0),
            ];
            let sid = ground_sketch(doc);
            doc.begin_sketch_gesture(sid).expect("gesture opens");
            for k in 0..4 {
                if let Err(e) = doc
                    .sketch_mut(sid)
                    .expect("ground sketch is live")
                    .add_segment(c[k], c[(k + 1) % 4])
                {
                    doc.cancel_sketch_gesture();
                    return Err(TestCaseError::fail(format!(
                        "step {step}: a lattice rectangle edge was refused: {e:?}"
                    )));
                }
            }
            if let Err(e) = doc.end_sketch_gesture(sid) {
                return Err(TestCaseError::fail(format!(
                    "step {step}: closing a rectangle gesture failed: {e:?}"
                )));
            }
        }
        DocOp::DrawCircleOnGround {
            cx,
            cy,
            r,
            segments,
        } => {
            let center = Point3::new(f64::from(*cx) * 0.5, f64::from(*cy) * 0.5, 0.0);
            let radius = f64::from(*r) * 0.5;
            let at = |i: usize| {
                let a = std::f64::consts::TAU * (i as f64) / (*segments as f64);
                Point3::new(
                    center.x + radius * trig::cos(a),
                    center.y + radius * trig::sin(a),
                    0.0,
                )
            };
            let sid = ground_sketch(doc);
            doc.begin_sketch_gesture(sid).expect("gesture opens");
            let mut failure = None;
            {
                let sk = doc.sketch_mut(sid).expect("ground sketch is live");
                match sk.begin_curve_with(kernel::CurveGeom { center, radius }) {
                    Err(e) => failure = Some(e),
                    Ok(_) => {
                        for i in 0..*segments {
                            if let Err(e) = sk.add_segment(at(i), at(i + 1)) {
                                failure = Some(e);
                                break;
                            }
                        }
                        sk.end_curve();
                    }
                }
            }
            if let Some(e) = failure {
                doc.cancel_sketch_gesture();
                return Err(TestCaseError::fail(format!(
                    "step {step}: a circle facet was refused: {e:?}"
                )));
            }
            if let Err(e) = doc.end_sketch_gesture(sid) {
                return Err(TestCaseError::fail(format!(
                    "step {step}: closing a circle gesture failed: {e:?}"
                )));
            }
        }
        DocOp::Draft {
            obj_sel,
            face_sel,
            ground,
            shape,
            a,
            b,
            sel,
            segments,
        } => {
            return apply_draft(
                doc, step, *obj_sel, *face_sel, *ground, *shape, *a, *b, *sel, *segments,
            )
            .map(|()| true);
        }
        DocOp::DrawDetached {
            obj_sel,
            face_sel,
            ground,
            circle,
            a,
            b,
            segments,
        } => {
            apply_draw_detached(
                doc, step, *obj_sel, *face_sel, *ground, *circle, *a, *b, *segments,
            )?;
        }
        DocOp::FrozenFaceDraft {
            obj_sel,
            face_sel,
            circle,
            a,
            b,
            segments,
        } => {
            // The frozen Object's index among the visible ones, which is
            // what `draft_lattice` selects by.
            let visible = doc.visible_object_ids();
            let frozen_of = |doc: &Document| -> Vec<usize> {
                (0..visible.len())
                    .filter(|&i| doc.node_frozen(NodeId::Object(visible[i])).is_some())
                    .collect()
            };
            let mut frozen = frozen_of(doc);
            // Nothing frozen yet: lock one first (its own undo step), so
            // the draw runs whether or not an earlier Lock picked an Object.
            if frozen.is_empty()
                && let Some(o) = nth(&visible, *obj_sel)
                && doc.set_nodes_locked(&[NodeId::Object(o)], true).is_ok()
            {
                frozen = frozen_of(doc);
            }
            if let Some(idx) = nth(&frozen, *obj_sel) {
                prop_assert!(
                    doc.face_draw_detaches(visible[idx]),
                    "step {}: a frozen Object's face draw does not detach",
                    step
                );
                // The step's own oracle, from after the lock above.
                let kept = lock_oracle::frozen_snapshot(doc);
                apply_draw_detached(doc, step, idx, *face_sel, false, *circle, *a, *b, *segments)?;
                lock_oracle::check_frozen_kept(doc, &kept, lock_oracle::StepKind::Edit)
                    .map_err(|e| TestCaseError::fail(format!("step {step}: {e}")))?;
            }
        }
        DocOp::EditDetached {
            sk_sel,
            mode,
            sel,
            d,
        } => {
            apply_edit_detached(doc, step, *sk_sel, *mode, *sel, *d)?;
        }
        DocOp::ExtrudeDetached {
            sk_sel,
            reg_sel,
            distance,
        } => {
            let Some(s) = nth(&detached_sketch_ids(doc), *sk_sel) else {
                return Ok(true);
            };
            let Ok(units) = doc.detached_sketch_units(s) else {
                return Err(TestCaseError::fail(format!(
                    "step {step}: a detached sketch has no listing"
                )));
            };
            let regions: Vec<_> = units.regions.iter().filter_map(|r| r.extrude).collect();
            let Some((sk, rid)) = nth(&regions, *reg_sel) else {
                return Ok(true);
            };
            prop_assert_eq!(
                sk,
                s,
                "step {}: a detached region extrudes as its own",
                step
            );
            let objects0 = doc.visible_object_ids().len();
            if doc.extrude_region(sk, rid, *distance).is_ok() {
                prop_assert_eq!(
                    doc.visible_object_ids().len(),
                    objects0 + 1,
                    "step {}: extruding a detached region makes one new object",
                    step
                );
                if let Some(now) = doc.sketch(s) {
                    prop_assert!(now.detached(), "step {}: the sketch lost its flag", step);
                }
            }
        }
        DocOp::MoveIsland {
            sk_sel,
            isl_sel,
            dx,
            dy,
        } => {
            let Some(sid) = nth(&free_sketch_ids(doc), *sk_sel) else {
                return Ok(true);
            };
            let ids: Vec<_> = doc.sketch(sid).expect("live").islands().keys().collect();
            let Some(island) = nth(&ids, *isl_sel) else {
                return Ok(true);
            };
            // An in-plane move never refuses on contact: it arranges like a
            // draw (unified-drafting decision 4). Any refusal is a bug.
            if let Err(e) = doc.transform_sketch_island(sid, island, &lattice_translation(*dx, *dy))
            {
                return Err(TestCaseError::fail(format!(
                    "step {step}: an in-plane island move was refused: {e:?}"
                )));
            }
        }
        DocOp::MoveIslands {
            sk_sel,
            a_sel,
            b_sel,
            dx,
            dy,
        } => {
            let Some(sid) = nth(&free_sketch_ids(doc), *sk_sel) else {
                return Ok(true);
            };
            let ids: Vec<_> = doc.sketch(sid).expect("live").islands().keys().collect();
            if ids.len() < 2 {
                return Ok(true);
            }
            // Two DISTINCT islands: b is a nonzero cyclic step from a.
            let ia = a_sel % ids.len();
            let ib = (ia + 1 + b_sel % (ids.len() - 1)) % ids.len();
            let (a, b) = (ids[ia], ids[ib]);
            if let Err(e) =
                doc.transform_sketch_islands(sid, &[a, b], &lattice_translation(*dx, *dy))
            {
                return Err(TestCaseError::fail(format!(
                    "step {step}: an in-plane two-island move was refused: {e:?}"
                )));
            }
        }
        DocOp::RemoveSketchEdge { sk_sel, edge_sel } => {
            let Some(sid) = nth(&free_sketch_ids(doc), *sk_sel) else {
                return Ok(true);
            };
            let ids: Vec<_> = doc.sketch(sid).expect("live").edges().keys().collect();
            let Some(edge) = nth(&ids, *edge_sel) else {
                return Ok(true);
            };
            doc.begin_sketch_gesture(sid).expect("gesture opens");
            let ok = doc.sketch_mut(sid).expect("live").remove_edge(edge).is_ok();
            if ok {
                let _ = doc.end_sketch_gesture(sid);
            } else {
                doc.cancel_sketch_gesture();
            }
        }
        DocOp::MoveSketchVertex {
            sk_sel,
            v_sel,
            mode,
            target_sel,
            dx,
            dy,
        } => {
            let Some(sid) = nth(&free_sketch_ids(doc), *sk_sel) else {
                return Ok(true);
            };
            let sk = doc.sketch(sid).expect("live");
            let verts: Vec<_> = sk.vertices().keys().collect();
            let Some(v) = nth(&verts, *v_sel) else {
                return Ok(true);
            };
            let here = sk.vertices()[v].position;
            let target = match mode {
                0 => nth(&verts, *target_sel)
                    .map(|t| sk.vertices()[t].position)
                    .unwrap_or(here),
                1 => {
                    let edges: Vec<_> = sk.edges().values().copied().collect();
                    nth(&edges, *target_sel)
                        .map(|e| {
                            let (a, b) =
                                (sk.vertices()[e.from].position, sk.vertices()[e.to].position);
                            Point3::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0, (a.z + b.z) / 2.0)
                        })
                        .unwrap_or(here)
                }
                _ => Point3::new(
                    here.x + f64::from(*dx) * 0.5,
                    here.y + f64::from(*dy) * 0.5,
                    here.z,
                ),
            };
            // A drag arranges like a draw; it refuses only structurally: an
            // incident edge collapsing onto its other end, or a region the
            // in-place drag would leave unprofileable (a pinch).
            match doc.move_sketch_vertex(sid, v, target) {
                Ok(_)
                | Err(DocumentError::Sketch(
                    SketchError::DegenerateSegment | SketchError::MalformedRegion,
                )) => {}
                Err(e) => {
                    return Err(TestCaseError::fail(format!(
                        "step {step}: a vertex drag was refused: {e:?}"
                    )));
                }
            }
        }
        DocOp::OffsetRegion {
            sk_sel,
            reg_sel,
            dist_sel,
        } => {
            let Some(sid) = nth(&free_sketch_ids(doc), *sk_sel) else {
                return Ok(true);
            };
            let ids: Vec<_> = doc.sketch(sid).expect("live").regions().keys().collect();
            let Some(region) = nth(&ids, *reg_sel) else {
                return Ok(true);
            };
            const DISTANCES: [f64; 6] = [0.25, -0.25, 0.5, -0.1, 0.1, -0.5];
            let d = DISTANCES[dist_sel % DISTANCES.len()];
            doc.begin_sketch_gesture(sid).expect("gesture opens");
            let ok = doc
                .sketch_mut(sid)
                .expect("live")
                .offset_region(region, d)
                .is_ok();
            if ok {
                let _ = doc.end_sketch_gesture(sid);
            } else {
                doc.cancel_sketch_gesture();
            }
        }
        DocOp::RefacetCurve {
            sk_sel,
            curve_sel,
            segments,
        } => {
            let Some(sid) = nth(&free_sketch_ids(doc), *sk_sel) else {
                return Ok(true);
            };
            let sk = doc.sketch(sid).expect("live");
            let mut curves: Vec<kernel::SketchCurveId> =
                sk.edges().values().filter_map(|e| e.curve).collect();
            curves.sort_unstable();
            curves.dedup();
            curves.retain(|c| sk.curve_geom(*c).is_some());
            let Some(curve) = nth(&curves, *curve_sel) else {
                return Ok(true);
            };
            doc.begin_sketch_gesture(sid).expect("gesture opens");
            let ok = doc
                .sketch_mut(sid)
                .expect("live")
                .refacet_curve(curve, *segments)
                .is_ok();
            if ok {
                let _ = doc.end_sketch_gesture(sid);
            } else {
                doc.cancel_sketch_gesture();
            }
        }
        DocOp::BeginCompound
        | DocOp::EndCompound
        | DocOp::AbortCompound
        | DocOp::CoalescedAttr { .. } => {
            unreachable!("applied by apply_compound_op")
        }
        // Applied by `run_doc_case`, which replaces the document.
        DocOp::Probe(_) => {}
        DocOp::Undo => {
            if doc.can_undo()
                && let Err(e) = doc.undo()
            {
                if !is_known_inverse_guard_gap(doc, &e, false) {
                    return Err(TestCaseError::fail(format!(
                        "step {step}: document undo failed: {e}"
                    )));
                }
                // Tolerated UnbuildPushPull gap: undo failed typed, the
                // document is untouched but its log can no longer unwind past
                // the refused inverse — abandon the round-trip for this case.
                note_round_trip("abandoned at a tolerated undo refusal");
                return Ok(false);
            }
        }
        DocOp::Redo => {
            if doc.can_redo()
                && let Err(e) = doc.redo()
            {
                if !is_known_inverse_guard_gap(doc, &e, true) {
                    return Err(TestCaseError::fail(format!(
                        "step {step}: document redo failed: {e}"
                    )));
                }
                note_round_trip("abandoned at a tolerated redo refusal");
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// Counts how a case's undo/redo round trip ended, split by whether the
/// case ran a Follow Me or extrude-as-new op (`FUZZ_STATS`).
fn note_round_trip(outcome: &str) {
    let kind = if CASE_HAS_FOLLOW.with(std::cell::Cell::get) {
        "follow"
    } else {
        "other"
    };
    fuzz_stat("RoundTrip", &format!("{outcome} {kind}"));
}

// ---------------------------------------------------------------------
// Follow Me and extrude-face-as-new-object ops (`apply_follow_op`).
//
// Each op draws what a person would — a profile square to a path, a path
// of sketch edges, a molding around a face rim, a face used as the
// profile — through ordinary sketch gestures, then calls the
// document-level entry point. The call is held to the kernel's documented
// contract (`run_follow`): a refusal must be one the entry point
// documents and leave the document and its history exactly as they were;
// a success adds exactly one undo step, clears redo, puts the new object
// where the entry point says (in the group, in the definition, at the top
// level), consumes the base of a merge and leaves every other source
// solid bit-identical.
//
// Setup steps that are legal by construction must succeed; the few that
// may legitimately refuse (a lock, nothing to pick from) skip with their
// own `FUZZ_STATS` label. `FUZZ_STATS=1` prints one `FUZZ_STAT <op>
// <outcome>` line per attempt.
// ---------------------------------------------------------------------

/// A pose for an instance made on demand (see [`arb_pose`]).
#[derive(Debug, Clone)]
struct PoseSeed {
    axis: (f64, f64, f64),
    angle: f64,
    scale: Vec3,
    offset: (f64, f64, f64),
}

impl PoseSeed {
    fn transform(&self) -> Option<Transform> {
        let rotate =
            Transform::rotation(Vec3::new(self.axis.0, self.axis.1, self.axis.2), self.angle)
                .ok()?;
        Some(
            rotate
                .then(&Transform::scale(self.scale))
                .then(&Transform::translation(Vec3::new(
                    self.offset.0,
                    self.offset.1,
                    self.offset.2,
                ))),
        )
    }
}

thread_local! {
    /// Whether the current case ran a Follow Me or extrude-as-new op, so a
    /// round trip abandoned at a tolerated undo refusal can be counted
    /// against them.
    static CASE_HAS_FOLLOW: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Where a Follow Me gesture happens: the world, or inside an instance's
/// definition (geometry then in definition-local coordinates).
#[derive(Clone, Copy)]
struct FollowFrame {
    inst: Option<(kernel::InstanceId, Transform)>,
    def: Option<kernel::ComponentId>,
}

fn fuzz_stat(op: &str, outcome: &str) {
    if std::env::var_os("FUZZ_STATS").is_some() {
        eprintln!("FUZZ_STAT {op} {outcome}");
    }
}

/// The frame an op works in and the objects it may pick from: every
/// visible world object, or the live members of the `sel`-th instance's
/// definition. An existing instance is preferred; one is made from `pose`
/// (a component from a top-level node, then a placement) only when there
/// is none, and counted. `None` (with a labeled stat) when there is
/// nothing to pick from or the setup legitimately refused.
fn follow_frame(
    doc: &mut Document,
    stat: &str,
    inst: Option<usize>,
    pose: &PoseSeed,
) -> Option<(FollowFrame, Vec<ObjectId>)> {
    let Some(sel) = inst else {
        return Some((
            FollowFrame {
                inst: None,
                def: None,
            },
            doc.visible_object_ids(),
        ));
    };
    if doc.instance_ids().is_empty() {
        if doc.component_ids().is_empty() {
            let Some(node) = nth(&doc.top_level_nodes(), sel) else {
                fuzz_stat(stat, "skipped nothing to make an instance from");
                return None;
            };
            // A node may legitimately refuse to become a component (a
            // lock, an open session).
            if let Err(e) = doc.make_component(&[node]) {
                fuzz_stat(
                    stat,
                    &format!("skipped make_component {}", refusal_name(&e)),
                );
                return None;
            }
        }
        let cid = nth(&doc.component_ids(), sel).expect("a component exists");
        let pose = pose
            .transform()
            .unwrap_or(Transform::translation(Vec3::new(3.0, 0.0, 0.0)));
        if let Err(e) = doc.place_instance(cid, pose) {
            fuzz_stat(
                stat,
                &format!("skipped place_instance {}", refusal_name(&e)),
            );
            return None;
        }
        fuzz_stat("InstanceBootstrap", "made");
    }
    let iid = nth(&doc.instance_ids(), sel).expect("an instance exists");
    let cid = doc
        .instance_def(iid)
        .expect("a live instance has a definition");
    let pose = doc.instance_pose(iid).expect("a live instance has a pose");
    let live: Vec<ObjectId> = doc
        .def_members(cid)
        .expect("live component resolves")
        .into_iter()
        .filter(|&o| doc.object(o).is_some())
        .collect();
    Some((
        FollowFrame {
            inst: Some((iid, pose)),
            def: Some(cid),
        },
        live,
    ))
}

/// A visible group, made from two top-level nodes when there is none.
fn follow_group(doc: &mut Document, stat: &str, sel: usize) -> Option<kernel::GroupId> {
    if let Some(g) = nth(&doc.group_ids(), sel) {
        return Some(g);
    }
    let nodes = doc.top_level_nodes();
    if nodes.len() < 2 {
        fuzz_stat(
            stat,
            "skipped no group to pick and too few nodes to make one",
        );
        return None;
    }
    match doc.group_nodes(&nodes[..2]) {
        Ok((g, _)) => {
            fuzz_stat("GroupBootstrap", "made");
            Some(g)
        }
        Err(e) => {
            fuzz_stat(stat, &format!("skipped group_nodes {}", refusal_name(&e)));
            None
        }
    }
}

/// The `face_sel`-th face of `oid`: its id, outer-loop corners, and normal.
fn pick_face(
    doc: &Document,
    oid: ObjectId,
    face_sel: usize,
) -> Option<(FaceId, Vec<Point3>, Vec3)> {
    let obj = doc.object(oid)?;
    let faces: Vec<FaceId> = obj.faces().keys().collect();
    let face = nth(&faces, face_sel)?;
    face_ring(obj, face)
}

fn face_ring(obj: &kernel::Object, face: FaceId) -> Option<(FaceId, Vec<Point3>, Vec3)> {
    let f = obj.faces().get(face)?;
    let corners: Vec<Point3> = obj.loop_positions(f.outer_loop).collect();
    if corners.len() < 3 {
        return None;
    }
    Some((face, corners, f.plane.normal()))
}

/// What a fresh sketch is inked with.
enum Ink {
    Loop(Vec<Point3>),
    /// Loops drawn in one gesture (an outer ring and a hole).
    Loops(Vec<Vec<Point3>>),
    Chain(Vec<Point3>),
    /// A faceted circle carrying its exact circle, in the plane spanned
    /// by `a` and `b`.
    Circle {
        center: Point3,
        radius: f64,
        segments: usize,
        a: Vec3,
        b: Vec3,
    },
}

fn seg(sk: &mut kernel::Sketch, failure: &mut Option<SketchError>, p: Point3, q: Point3) {
    if failure.is_none()
        && let Err(e) = sk.add_segment(p, q)
    {
        *failure = Some(e);
    }
}

/// The variant name of a refusal, for the `FUZZ_STATS` tallies.
fn refusal_name(e: &DocumentError) -> String {
    let head: String = format!("{e:?}")
        .chars()
        .take_while(|c| c.is_alphanumeric())
        .collect();
    let inner = match e {
        DocumentError::Blend(b) => format!("{b:?}"),
        DocumentError::FollowMe(b) => format!("{b:?}"),
        DocumentError::Extrude(b) => format!("{b:?}"),
        DocumentError::Boolean(b) => format!("{b:?}"),
        _ => String::new(),
    };
    let inner: String = inner.chars().take_while(|c| c.is_alphanumeric()).collect();
    if inner.is_empty() {
        head
    } else {
        format!("{head}.{inner}")
    }
}

/// Opens a fresh sketch on `plane` (frame-local) and inks it in ONE sketch
/// gesture. `Ok(None)` only for the refusals a lock or session can
/// legitimately give (a labeled skip); every other failure of a step that
/// is legal by construction fails the case.
fn ink_sketch(
    doc: &mut Document,
    stat: &str,
    frame: &FollowFrame,
    plane: Plane,
    ink: &Ink,
) -> Result<Option<kernel::SketchId>, TestCaseError> {
    let sid = match frame.inst {
        None => doc.add_sketch(plane),
        Some((iid, pose)) => {
            let world_plane = pose.apply_plane_keeping_side(&plane).map_err(|e| {
                TestCaseError::fail(format!("{stat}: a live pose will not map a plane: {e:?}"))
            })?;
            match doc.begin_sketch_on_plane_in_instance(iid, world_plane) {
                Ok((sid, _)) => sid,
                Err(
                    e @ (DocumentError::LockedNode { .. }
                    | DocumentError::NewerNode { .. }
                    | DocumentError::ExplodeSessionOpen),
                ) => {
                    fuzz_stat(
                        stat,
                        &format!("skipped begin sketch in instance {}", refusal_name(&e)),
                    );
                    return Ok(None);
                }
                Err(e) => {
                    return Err(TestCaseError::fail(format!(
                        "{stat}: beginning a sketch in an instance failed: {e:?}"
                    )));
                }
            }
        }
    };
    doc.begin_sketch_gesture(sid).map_err(|e| {
        TestCaseError::fail(format!("{stat}: opening a sketch gesture failed: {e:?}"))
    })?;
    let mut failure = None;
    {
        let sk = doc.sketch_mut(sid).expect("sketch just created");
        match ink {
            Ink::Loop(pts) => {
                for k in 0..pts.len() {
                    seg(sk, &mut failure, pts[k], pts[(k + 1) % pts.len()]);
                }
            }
            Ink::Loops(loops) => {
                for pts in loops {
                    for k in 0..pts.len() {
                        seg(sk, &mut failure, pts[k], pts[(k + 1) % pts.len()]);
                    }
                }
            }
            Ink::Chain(pts) => {
                for w in pts.windows(2) {
                    seg(sk, &mut failure, w[0], w[1]);
                }
            }
            Ink::Circle {
                center,
                radius,
                segments,
                a,
                b,
            } => {
                let at = |i: usize| {
                    let t = std::f64::consts::TAU * (i as f64) / (*segments as f64);
                    *center + *a * (radius * trig::cos(t)) + *b * (radius * trig::sin(t))
                };
                match sk.begin_curve_with(kernel::CurveGeom {
                    center: *center,
                    radius: *radius,
                }) {
                    Err(e) => failure = Some(e),
                    Ok(_) => {
                        for i in 0..*segments {
                            seg(sk, &mut failure, at(i), at(i + 1));
                        }
                        sk.end_curve();
                    }
                }
            }
        }
    }
    if let Some(e) = failure {
        doc.cancel_sketch_gesture();
        return Err(TestCaseError::fail(format!(
            "{stat}: a segment of a legal drawing was refused: {e:?}"
        )));
    }
    doc.end_sketch_gesture(sid).map_err(|e| {
        TestCaseError::fail(format!(
            "{stat}: closing a follow-me drawing gesture failed: {e:?}"
        ))
    })?;
    Ok(Some(sid))
}

/// The profile shapes a Follow Me drawing uses.
#[derive(Clone, Copy, PartialEq)]
enum ProfKind {
    Rect,
    Circle,
    Hole,
}

#[allow(clippy::too_many_arguments)]
/// Draws a profile in the plane through `o` spanned by `a` and `b`,
/// covering `[u.0, u.1] x [v.0, v.1]` (a circle fills the smaller side; a
/// hole is a quarter-size rectangle inside), and returns its sketch and
/// the region to sweep. `Ok(None)` is a labeled skip.
fn ink_profile(
    doc: &mut Document,
    stat: &str,
    frame: &FollowFrame,
    kind: ProfKind,
    o: Point3,
    a: Vec3,
    b: Vec3,
    u: (f64, f64),
    v: (f64, f64),
) -> Result<Option<(kernel::SketchId, SketchRegionId)>, TestCaseError> {
    let outer = vec![
        o + a * u.0 + b * v.0,
        o + a * u.1 + b * v.0,
        o + a * u.1 + b * v.1,
        o + a * u.0 + b * v.1,
    ];
    let (plane, ink) = match kind {
        ProfKind::Rect | ProfKind::Hole => {
            let Ok(plane) = Plane::from_polygon(&outer) else {
                // A degenerate rectangle (a collapsed edge) has no plane.
                fuzz_stat(stat, "skipped degenerate profile rectangle");
                return Ok(None);
            };
            let ink = if kind == ProfKind::Hole {
                let (cu, cv) = ((u.0 + u.1) * 0.5, (v.0 + v.1) * 0.5);
                let (hu, hv) = ((u.1 - u.0) * 0.125, (v.1 - v.0) * 0.125);
                Ink::Loops(vec![
                    outer,
                    vec![
                        o + a * (cu - hu) + b * (cv - hv),
                        o + a * (cu + hu) + b * (cv - hv),
                        o + a * (cu + hu) + b * (cv + hv),
                        o + a * (cu - hu) + b * (cv + hv),
                    ],
                ])
            } else {
                Ink::Loop(outer)
            };
            (plane, ink)
        }
        ProfKind::Circle => {
            let center = o + a * ((u.0 + u.1) * 0.5) + b * ((v.0 + v.1) * 0.5);
            let radius = ((u.1 - u.0).abs().min((v.1 - v.0).abs()) * 0.5).max(0.02);
            let Ok(normal) = a.cross(b).normalized() else {
                fuzz_stat(stat, "skipped degenerate profile frame");
                return Ok(None);
            };
            (
                Plane::from_point_normal(center, normal).expect("unit normal"),
                Ink::Circle {
                    center,
                    radius,
                    segments: 24,
                    a,
                    b,
                },
            )
        }
    };
    let Some(sid) = ink_sketch(doc, stat, frame, plane, &ink)? else {
        return Ok(None);
    };
    let sk = doc.sketch(sid).expect("just drawn");
    let region = if kind == ProfKind::Hole {
        sk.regions()
            .iter()
            .find(|(_, r)| !r.holes.is_empty())
            .map(|(id, _)| id)
    } else {
        sk.regions().keys().next()
    };
    match region {
        Some(r) => Ok(Some((sid, r))),
        None if kind == ProfKind::Hole => {
            fuzz_stat(stat, "skipped no region with a hole formed");
            Ok(None)
        }
        None => Err(TestCaseError::fail(format!(
            "{stat}: a closed profile drawing made no region"
        ))),
    }
}

/// Draws a path and returns the sketch-edge path over all its edges.
fn ink_path(
    doc: &mut Document,
    stat: &str,
    frame: &FollowFrame,
    plane: Plane,
    ink: &Ink,
) -> Result<Option<FollowMePath>, TestCaseError> {
    let Some(sketch) = ink_sketch(doc, stat, frame, plane, ink)? else {
        return Ok(None);
    };
    let edges: Vec<kernel::SketchEdgeId> = doc
        .sketch(sketch)
        .map(|s| s.edges().keys().collect())
        .unwrap_or_default();
    prop_assert!(!edges.is_empty(), "{stat}: a drawn path has no edges");
    Ok(Some(FollowMePath::SketchEdges { sketch, edges }))
}

type FollowResult = Result<(ObjectId, kernel::DocChange), DocumentError>;

/// The refusals an entry point may give a legal call, per its contract.
#[derive(Clone, Copy, Default)]
struct Allow {
    /// `FollowMe(_)`: the sweep's own typed refusals, except the ones
    /// below that a legal-by-construction call cannot raise
    /// (`UnknownPathEdge` is never allowed).
    follow: bool,
    /// `FollowMe(EmptyPath)`: only when the stop is nothing (or less than
    /// the merge tolerance).
    empty_path: bool,
    /// `FollowMe(PathBranches | PathDisconnected)`: only for a path whose
    /// drawing can overlap itself (a polyline of several segments).
    branches: bool,
    /// `FollowMe(PathDetachedFromProfile)`: only for a closed path (an open
    /// one is carried to the profile) whose profile plane may miss it.
    detached: bool,
    /// `Extrude(_)`: a degenerate profile or distance;
    /// `DistanceTooSmall` only when `tiny_distance`.
    extrude: bool,
    /// `Extrude(DistanceTooSmall)`: the (local) distance is below the
    /// merge tolerance.
    tiny_distance: bool,
    /// `Boolean(_)`: a merge the boolean engine refuses.
    boolean: bool,
    /// `LockedNode` or `NewerNode`, only while something is locked or
    /// frozen by newer data (a grouped birth, a merge consuming its base, a
    /// definition edit).
    lock: bool,
    /// `GroupedOperand`: a merge whose base really sits in a group.
    grouped_operand: bool,
    /// `AmbiguousInstanceScale`: a length mapped through a pose that is
    /// not a similarity (a stop, an extrusion distance).
    scale: bool,
    /// `UnknownFace`: a face whose boundary cannot make a profile (the
    /// implementation also answers it then, `profile_from_face`).
    face: bool,
}

fn refusal_ok(
    e: &DocumentError,
    a: &Allow,
    (locked, newer): (bool, bool),
    base_in_group: bool,
) -> bool {
    use kernel::FollowMeError as F;
    match e {
        DocumentError::FollowMe(f) => {
            a.follow
                && match f {
                    F::UnknownPathEdge => false,
                    F::EmptyPath => a.empty_path,
                    F::PathBranches | F::PathDisconnected => a.branches,
                    F::PathDetachedFromProfile => a.detached,
                    _ => true,
                }
        }
        DocumentError::Extrude(x) => {
            a.extrude && (a.tiny_distance || *x != kernel::ExtrudeError::DistanceTooSmall)
        }
        DocumentError::Boolean(_) => a.boolean,
        DocumentError::LockedNode { .. } | DocumentError::NewerNode { .. } => {
            a.lock && freeze_refusal(e, locked, newer)
        }
        DocumentError::GroupedOperand => a.grouped_operand && base_in_group,
        DocumentError::AmbiguousInstanceScale => a.scale,
        DocumentError::UnknownFace => a.face,
        _ => false,
    }
}

/// What a successful call must have done.
#[derive(Default)]
struct Expect {
    /// The result is born inside this group.
    group: Option<kernel::GroupId>,
    /// The result is a member of this definition (and no world object).
    def: Option<kernel::ComponentId>,
    /// A merge: this base object is consumed.
    consumes: Option<ObjectId>,
    /// These objects must come out bit-identical.
    untouched: Vec<ObjectId>,
}

/// A refusal the call is asked for on purpose.
struct Must {
    what: &'static str,
    holds: fn(&DocumentError) -> bool,
}

/// Runs one kernel call and holds it to the contract (see the section
/// header). Returns whether it succeeded.
fn run_follow(
    doc: &mut Document,
    stat: &str,
    allow: Allow,
    expect: &Expect,
    must: Option<Must>,
    call: impl FnOnce(&mut Document) -> FollowResult,
) -> Result<bool, TestCaseError> {
    let before = doc.state_hash();
    let (undo, redo) = (doc.undo_depth(), doc.redo_depth());
    let locked = anything_locked(doc);
    let newer = anything_newer_frozen(doc);
    let base_in_group = expect.consumes.is_some_and(|b| {
        doc.group_ids().into_iter().any(|g| {
            doc.group_members(g)
                .is_some_and(|m| m.contains(&NodeId::Object(b)))
        })
    });
    let polygons: Vec<_> = expect
        .untouched
        .iter()
        .map(|&o| doc.object(o).map(|x| x.to_polygons()))
        .collect();
    let base_volume = expect
        .consumes
        .and_then(|b| doc.object(b))
        .map(|o| o.signed_volume());
    match call(doc) {
        Ok((id, _)) => {
            if let Some(m) = &must {
                return Err(TestCaseError::fail(format!(
                    "{stat}: the call succeeded, but {} must refuse",
                    m.what
                )));
            }
            let mut label = String::from("ok");
            prop_assert!(
                doc.object(id).is_some(),
                "{stat}: the new object {id:?} does not resolve"
            );
            prop_assert_eq!(
                doc.undo_depth(),
                undo + 1,
                "{}: not exactly one undo step",
                stat
            );
            prop_assert_eq!(doc.redo_depth(), 0, "{}: redo was not cleared", stat);
            match (expect.group, expect.def) {
                (Some(g), _) => prop_assert!(
                    doc.group_members(g)
                        .is_some_and(|m| m.contains(&NodeId::Object(id))),
                    "{}: the result is not inside its group",
                    stat
                ),
                (None, Some(cid)) => {
                    prop_assert!(
                        doc.def_members(cid).is_some_and(|m| m.contains(&id)),
                        "{}: the result is not a member of the definition",
                        stat
                    );
                    prop_assert!(
                        !doc.visible_object_ids().contains(&id),
                        "{}: an in-instance result is also a world object",
                        stat
                    );
                }
                (None, None) => prop_assert!(
                    doc.visible_object_ids().contains(&id)
                        && doc.top_level_nodes().contains(&NodeId::Object(id)),
                    "{}: the result is not a top-level world object",
                    stat
                ),
            }
            if let Some(base) = expect.consumes {
                prop_assert!(
                    doc.object(base).is_none(),
                    "{}: a merge left its base live",
                    stat
                );
                if let (Some(bv), Some(now)) =
                    (base_volume, doc.object(id).map(|o| o.signed_volume()))
                {
                    label += if now < bv - 1e-9 {
                        ".carve"
                    } else if now > bv + 1e-9 {
                        ".union"
                    } else {
                        ".same"
                    };
                }
            }
            for (&o, was) in expect.untouched.iter().zip(&polygons) {
                prop_assert_eq!(
                    doc.object(o).map(|x| x.to_polygons()),
                    was.clone(),
                    "{}: source solid {:?} was changed",
                    stat,
                    o
                );
            }
            fuzz_stat(stat, &label);
            Ok(true)
        }
        Err(e) => {
            fuzz_stat(stat, &format!("refused {}", refusal_name(&e)));
            if let Some(m) = &must {
                // A lock refuses before the sweep is tried.
                prop_assert!(
                    (m.holds)(&e) || freeze_refusal(&e, locked, newer),
                    "{}: expected {}, the kernel answered {:?}",
                    stat,
                    m.what,
                    e
                );
            } else {
                prop_assert!(
                    refusal_ok(&e, &allow, (locked, newer), base_in_group),
                    "{}: an entry point's refusal outside its contract: {:?}",
                    stat,
                    e
                );
            }
            prop_assert_eq!(
                doc.state_hash(),
                before,
                "{} refused ({:?}) but changed the document",
                stat,
                e
            );
            prop_assert_eq!(doc.undo_depth(), undo, "{} refused but moved undo", stat);
            prop_assert_eq!(doc.redo_depth(), redo, "{} refused but moved redo", stat);
            Ok(false)
        }
    }
}

/// Sweep options for an op: twist and end scale only on an open path.
fn follow_opts(open: bool, twist: f64, end_scale: f64) -> SweepOptions {
    if open {
        SweepOptions {
            twist,
            end_scale,
            stations: None,
        }
    } else {
        SweepOptions::default()
    }
}

fn path_length(points: &[Point3], closed: bool) -> f64 {
    let n = points.len();
    let mut total = 0.0;
    for i in 0..n.saturating_sub(1) {
        total += (points[i + 1] - points[i]).length();
    }
    if closed && n > 1 {
        total += (points[0] - points[n - 1]).length();
    }
    total
}

/// A sketch path in a (possibly stood-up) plane and the frame its profile
/// sits in.
struct SketchPathPlan {
    ink: Ink,
    plane: Plane,
    /// Where the profile is centered when attached, and its two axes; the
    /// profile plane's normal is the path's direction there.
    origin: Point3,
    axes: (Vec3, Vec3),
    /// The path's direction at the profile (the profile plane's normal).
    dir: Vec3,
    length: f64,
    open: bool,
    circle: Option<f64>,
    /// How many segments the drawn path has.
    segments: usize,
}

#[allow(clippy::too_many_arguments)]
fn plan_sketch_path(
    shape: u8,
    start: (i32, i32),
    heading: u8,
    tilt: u8,
    lens: [u8; 3],
    turns: [u8; 2],
    segs: usize,
    t: f64,
) -> SketchPathPlan {
    // The path's plane: the ground turned about x by 0, 30, 60 or 90
    // degrees; (ex, ey) span it and ez is its normal.
    let theta = [
        0.0,
        std::f64::consts::FRAC_PI_6,
        std::f64::consts::FRAC_PI_3,
        std::f64::consts::FRAC_PI_2,
    ][usize::from(tilt % 4)];
    let ex = Vec3::new(1.0, 0.0, 0.0);
    let ey = Vec3::new(0.0, trig::cos(theta), trig::sin(theta));
    let ez = ex.cross(ey);
    let p0 = Point3::ORIGIN + ex * (f64::from(start.0) * 0.5) + ey * (f64::from(start.1) * 0.5);
    // Even headings are the four axis directions, odd ones any direction.
    let d0 = if heading.is_multiple_of(2) {
        [ex, ey, -ex, -ey][usize::from(heading / 2 % 4)]
    } else {
        let a = f64::from(heading) / 255.0 * std::f64::consts::TAU;
        ex * trig::cos(a) + ey * trig::sin(a)
    };
    let side = |d: Vec3| d.cross(ez);
    // Short segments against wide profiles hit the tight-bend limits.
    let table = [0.25, 0.5, 0.8, 1.0, 1.5, 2.0, 2.5, 3.0];
    let len = |k: usize| table[usize::from(lens[k] % 8)];
    let plane = Plane::from_point_normal(p0, ez).expect("unit normal");
    match shape % 3 {
        0 => {
            // Quarter and eighth turns, and sharp ones up to hairpins.
            let angles = [
                std::f64::consts::FRAC_PI_2,
                -std::f64::consts::FRAC_PI_2,
                std::f64::consts::FRAC_PI_4,
                -std::f64::consts::FRAC_PI_4,
                2.356_194_5,
                -2.356_194_5,
                2.967_059_7,
                -3.054_326_2,
            ];
            let count = 1 + segs % 3;
            let mut pts = vec![p0];
            let mut d = d0;
            for k in 0..count {
                let last = *pts.last().expect("starts with p0");
                pts.push(last + d * len(k));
                if k < 2 {
                    let a = angles[usize::from(turns[k] % 8)];
                    d = d * trig::cos(a) + ez.cross(d) * trig::sin(a);
                }
            }
            let length = path_length(&pts, false);
            SketchPathPlan {
                ink: Ink::Chain(pts),
                plane,
                origin: p0,
                axes: (side(d0), ez),
                dir: d0,
                length,
                open: true,
                circle: None,
                segments: count,
            }
        }
        1 => {
            let (w, h) = (
                1.5 + f64::from(lens[0] % 4) * 0.5,
                1.5 + f64::from(lens[1] % 4) * 0.5,
            );
            let e1 = ez.cross(d0);
            let mut pts = vec![p0, p0 + d0 * w, p0 + d0 * w + e1 * h, p0 + e1 * h];
            if heading >= 128 {
                pts.reverse();
            }
            let first = (pts[1] - pts[0]).normalized().unwrap_or(d0);
            let origin = pts[0] + (pts[1] - pts[0]) * t;
            let length = path_length(&pts, true);
            SketchPathPlan {
                ink: Ink::Loop(pts),
                plane,
                origin,
                axes: (side(first), ez),
                dir: first,
                length,
                open: false,
                circle: None,
                segments: 4,
            }
        }
        _ => {
            let radius = 1.0 + f64::from(lens[0] % 4) * 0.5;
            let e1 = ez.cross(d0);
            let rim = p0 + d0 * radius;
            SketchPathPlan {
                ink: Ink::Circle {
                    center: p0,
                    radius,
                    segments: 24,
                    a: d0,
                    b: e1,
                },
                plane,
                origin: rim,
                // Radial and along the axis; the circle's tangent at the
                // rim is the profile plane's normal.
                axes: (d0, ez),
                dir: e1,
                length: std::f64::consts::TAU * radius,
                open: false,
                circle: Some(radius),
                segments: 24,
            }
        }
    }
}

fn mark_follow_case() {
    CASE_HAS_FOLLOW.with(|c| c.set(true));
}

fn apply_follow_op(doc: &mut Document, op: &DocOp) -> Result<(), TestCaseError> {
    mark_follow_case();
    match op {
        DocOp::FollowAlongSketch {
            inst,
            pose,
            shape,
            start,
            heading,
            lens,
            turns,
            segs,
            t,
            prof,
            attach,
            entry,
            stop,
            twist,
            end_scale,
            group_sel,
            tilt,
            skew,
            pshape,
            lathe,
            bad,
        } => {
            let base = format!(
                "FollowAlongSketch{}",
                if inst.is_some() { "/inst" } else { "" }
            );
            let Some((frame, _)) = follow_frame(doc, &base, *inst, pose) else {
                return Ok(());
            };
            // A refusal asked for on purpose needs a path that otherwise
            // sweeps: attached, a plain rectangle or open polyline.
            let (shape, attach) = match bad % 4 {
                1 => (1, true),
                2 | 3 => (0, true),
                _ => (*shape, *attach),
            };
            // A straight single segment, so the only refusal in play is the
            // one asked for.
            let segs = if matches!(bad % 4, 2 | 3) { 0 } else { *segs };
            let plan = plan_sketch_path(shape, *start, *heading, *tilt, *lens, *turns, segs, *t);
            let Some(path) = ink_path(doc, &base, &frame, plan.plane, &plan.ink)? else {
                return Ok(());
            };
            let (half, du, dv) = *prof;
            let (du, dv) = if attach { (0.0, 0.0) } else { (du, dv) };
            let mut ulo = du - half;
            let mut uhi = du + half;
            // A lathe profile may touch or cross the axis of revolution.
            if let Some(r) = plan.circle {
                match lathe % 4 {
                    1 => {
                        ulo = -r;
                        uhi = -r + 4.0 * half;
                    }
                    2 => {
                        ulo = -r - half;
                        uhi = -r + 3.0 * half;
                    }
                    _ => {}
                }
            }
            // Lean the profile off square (the sweep folds it back).
            let (a, mut b) = plan.axes;
            if *skew != 0.0 {
                b = b * trig::cos(*skew) + plan.dir * trig::sin(*skew);
            }
            let kind = match pshape % 3 {
                1 => ProfKind::Circle,
                2 => ProfKind::Hole,
                _ => ProfKind::Rect,
            };
            let Some((sid, region)) = ink_profile(
                doc,
                &base,
                &frame,
                kind,
                plan.origin,
                a,
                b,
                (ulo, uhi),
                (dv - half * 0.7, dv + half * 0.7),
            )?
            else {
                return Ok(());
            };
            let mut stop_len = stop.map(|f| f * plan.length);
            let mut opts = follow_opts(plan.open, *twist, *end_scale);
            // The refusals asked for on purpose (the sweep's contract:
            // twist and scale need an open path; a negative stop sweeps
            // the other way round a closed loop and refuses on an open
            // one; a stop of nothing is `EmptyPath`).
            let must = match bad % 4 {
                1 => {
                    stop_len = None;
                    // A non-default option, whatever was drawn: an end scale of
                    // exactly 1 with no twist would be no request at all.
                    let scale = if (*end_scale - 1.0).abs() < 1e-9 {
                        0.75
                    } else {
                        *end_scale
                    };
                    opts = SweepOptions {
                        twist: *twist,
                        end_scale: scale,
                        stations: None,
                    };
                    Some(Must {
                        what: "twist and end scale on a closed path",
                        holds: |e| {
                            matches!(
                                e,
                                DocumentError::FollowMe(kernel::FollowMeError::TwistNeedsOpenPath)
                            )
                        },
                    })
                }
                2 => {
                    stop_len = Some(-(0.2 + 0.5 * plan.length.min(2.0)));
                    Some(Must {
                        what: "a negative stop on an open path (EmptyPath)",
                        holds: |e| {
                            matches!(e, DocumentError::FollowMe(kernel::FollowMeError::EmptyPath))
                        },
                    })
                }
                3 => {
                    stop_len = Some(0.0);
                    Some(Must {
                        what: "a stop of nothing",
                        holds: |e| {
                            matches!(e, DocumentError::FollowMe(kernel::FollowMeError::EmptyPath))
                        },
                    })
                }
                _ => None,
            };
            if frame
                .inst
                .is_some_and(|(_, p)| p.similarity_scale().is_none())
                && stop_len.is_some()
                && matches!(bad % 4, 2 | 3)
            {
                fuzz_stat(&base, "skipped a stop through a non-similarity pose");
                return Ok(());
            }
            let is_bad = must.is_some();
            let tag = |s: &str| format!("{base}.{s}{}", if is_bad { ".bad" } else { "" });
            let non_similarity = frame
                .inst
                .is_some_and(|(_, p)| p.similarity_scale().is_none());
            let mut allow = Allow {
                follow: true,
                empty_path: stop_len.is_some_and(|x| x.abs() < 1e-6),
                branches: plan.open && plan.segments > 1,
                detached: !plan.open && *skew != 0.0,
                scale: non_similarity && stop_len.is_some(),
                lock: frame.inst.is_some(),
                ..Allow::default()
            };
            match frame.inst {
                Some((iid, _)) => {
                    let cid = frame.def.expect("an instance frame has its definition");
                    let ex = Expect {
                        def: Some(cid),
                        ..Expect::default()
                    };
                    let o = opts;
                    run_follow(doc, &tag("in_instance_with"), allow, &ex, must, |d| {
                        d.follow_me_in_instance_with(iid, sid, region, &path, stop_len, o)
                    })?;
                }
                None => {
                    // The form actually called names the stat; a grouped
                    // form with no group to pick makes one.
                    // Only the `_with` forms carry twist and scale.
                    let mut which = if bad % 4 == 1 { 2 } else { *entry % 5 };
                    let group = if which >= 3 {
                        match follow_group(doc, &base, *group_sel) {
                            Some(g) => Some(g),
                            None => {
                                which = 2;
                                None
                            }
                        }
                    } else {
                        None
                    };
                    let ex = Expect {
                        group,
                        ..Expect::default()
                    };
                    allow.lock = group.is_some();
                    match (which, group) {
                        (0, _) if stop_len.is_none() && opts.is_default() => {
                            run_follow(doc, &tag("follow_me"), allow, &ex, must, |d| {
                                d.follow_me(sid, region, &path)
                            })?;
                        }
                        (1, _) => {
                            let s = stop_len.unwrap_or(plan.length * 0.6);
                            run_follow(doc, &tag("follow_me_to"), allow, &ex, must, |d| {
                                d.follow_me_to(sid, region, &path, s)
                            })?;
                        }
                        (3, Some(g)) if opts.is_default() => {
                            run_follow(doc, &tag("follow_me_grouped"), allow, &ex, must, |d| {
                                d.follow_me_grouped(sid, region, &path, stop_len, g)
                            })?;
                        }
                        (3 | 4, Some(g)) => {
                            let o = opts;
                            run_follow(
                                doc,
                                &tag("follow_me_grouped_with"),
                                allow,
                                &ex,
                                must,
                                |d| d.follow_me_grouped_with(sid, region, &path, stop_len, g, o),
                            )?;
                        }
                        _ => {
                            let o = opts;
                            run_follow(doc, &tag("follow_me_with"), allow, &ex, must, |d| {
                                d.follow_me_with(sid, region, &path, stop_len, o)
                            })?;
                        }
                    }
                }
            }
        }
        DocOp::FollowAroundFace {
            inst,
            pose,
            obj_sel,
            face_sel,
            edge_sel,
            t,
            prof,
            entry,
            stop,
        } => {
            let base = format!(
                "FollowAroundFace{}",
                if inst.is_some() { "/inst" } else { "" }
            );
            let Some((frame, objs)) = follow_frame(doc, &base, *inst, pose) else {
                return Ok(());
            };
            let Some(oid) = nth(&objs, *obj_sel) else {
                fuzz_stat(&base, "skipped no object");
                return Ok(());
            };
            let Some((face, ring, normal)) = pick_face(doc, oid, *face_sel) else {
                fuzz_stat(&base, "skipped no face with a loop");
                return Ok(());
            };
            let n = ring.len();
            let i = edge_sel % n;
            let (p, q) = (ring[i], ring[(i + 1) % n]);
            let Ok(d) = (q - p).normalized() else {
                fuzz_stat(&base, "skipped degenerate edge");
                return Ok(());
            };
            let Ok(w) = d.cross(normal).normalized() else {
                fuzz_stat(&base, "skipped degenerate frame");
                return Ok(());
            };
            let m = p + (q - p) * *t;
            let (u0, v0, su, sv) = *prof;
            let Some((sid, region)) = ink_profile(
                doc,
                &base,
                &frame,
                ProfKind::Rect,
                m,
                w,
                normal,
                (u0, u0 + su),
                (v0, v0 + sv),
            )?
            else {
                return Ok(());
            };
            let path = FollowMePath::FaceLoop { object: oid, face };
            let stop_len = stop.map(|f| f * path_length(&ring, true));
            let which = *entry % 3;
            let merges = which != 0;
            let non_similarity = frame
                .inst
                .is_some_and(|(_, p)| p.similarity_scale().is_none());
            let allow = Allow {
                follow: true,
                empty_path: stop_len.is_some_and(|x| x.abs() < 1e-6),
                boolean: merges,
                grouped_operand: merges,
                lock: merges || frame.inst.is_some(),
                scale: non_similarity && stop_len.is_some(),
                ..Allow::default()
            };
            let ex = Expect {
                def: frame.def,
                consumes: merges.then_some(oid),
                // A plain sweep around a face leaves that solid alone.
                untouched: if merges { Vec::new() } else { vec![oid] },
                ..Expect::default()
            };
            match (frame.inst, which) {
                (None, 0) => {
                    run_follow(doc, &format!("{base}.follow_me"), allow, &ex, None, |d| {
                        d.follow_me(sid, region, &path)
                    })?;
                }
                (None, 1) => {
                    run_follow(doc, &format!("{base}.merged"), allow, &ex, None, |d| {
                        d.follow_me_merged(sid, region, &path, stop_len)
                    })?;
                }
                (None, _) => {
                    run_follow(doc, &format!("{base}.merged_with"), allow, &ex, None, |d| {
                        d.follow_me_merged_with(
                            sid,
                            region,
                            &path,
                            stop_len,
                            SweepOptions::default(),
                        )
                    })?;
                }
                (Some((iid, _)), 0) => {
                    run_follow(
                        doc,
                        &format!("{base}.in_instance_with"),
                        allow,
                        &ex,
                        None,
                        |d| {
                            d.follow_me_in_instance_with(
                                iid,
                                sid,
                                region,
                                &path,
                                stop_len,
                                SweepOptions::default(),
                            )
                        },
                    )?;
                }
                (Some((iid, _)), 1) => {
                    run_follow(
                        doc,
                        &format!("{base}.merged_in_instance"),
                        allow,
                        &ex,
                        None,
                        |d| d.follow_me_merged_in_instance(iid, sid, region, &path, stop_len),
                    )?;
                }
                (Some((iid, _)), _) => {
                    run_follow(
                        doc,
                        &format!("{base}.merged_in_instance_with"),
                        allow,
                        &ex,
                        None,
                        |d| {
                            d.follow_me_merged_in_instance_with(
                                iid,
                                sid,
                                region,
                                &path,
                                stop_len,
                                SweepOptions::default(),
                            )
                        },
                    )?;
                }
            }
        }
        DocOp::FollowFromFace {
            inst,
            pose,
            obj_sel,
            face_sel,
            path_face,
            back,
            len,
            turn,
            entry,
            stop,
            twist,
            end_scale,
        } => {
            let base = format!(
                "FollowFromFace{}",
                if inst.is_some() { "/inst" } else { "" }
            );
            let Some((frame, objs)) = follow_frame(doc, &base, *inst, pose) else {
                return Ok(());
            };
            let Some(oid) = nth(&objs, *obj_sel) else {
                fuzz_stat(&base, "skipped no object");
                return Ok(());
            };
            let Some((face, ring, normal)) = pick_face(doc, oid, *face_sel) else {
                fuzz_stat(&base, "skipped no face with a loop");
                return Ok(());
            };
            // A closed path refuses twist and end scale typed; only an open
            // sketch chain carries them.
            let mut open = false;
            let mut length;
            let mut merges = false;
            let path = match path_face {
                Some((po, pf, adjacent)) => {
                    let (path_obj, path_face_id) = if *adjacent {
                        // A face of the profile's own solid that shares an
                        // edge with it.
                        let obj = doc.object(oid).expect("picked object");
                        let neighbors: Vec<FaceId> = obj
                            .edges()
                            .keys()
                            .filter_map(|e| obj.edge_faces_for_test(e))
                            .filter_map(|(a, b)| {
                                if a == face {
                                    Some(b)
                                } else if b == face {
                                    Some(a)
                                } else {
                                    None
                                }
                            })
                            .filter(|&g| g != face)
                            .collect();
                        let Some(g) = nth(&neighbors, *pf) else {
                            fuzz_stat(&base, "skipped face has no neighbor");
                            return Ok(());
                        };
                        (oid, g)
                    } else {
                        let Some(po) = nth(&objs, *po) else {
                            fuzz_stat(&base, "skipped no path object");
                            return Ok(());
                        };
                        let Some((g, _, _)) = pick_face(doc, po, *pf) else {
                            fuzz_stat(&base, "skipped no path face");
                            return Ok(());
                        };
                        (po, g)
                    };
                    let Some((_, path_ring, _)) =
                        face_ring(doc.object(path_obj).expect("picked object"), path_face_id)
                    else {
                        fuzz_stat(&base, "skipped path face has no loop");
                        return Ok(());
                    };
                    length = path_length(&path_ring, true);
                    merges = path_obj == oid;
                    FollowMePath::FaceLoop {
                        object: path_obj,
                        face: path_face_id,
                    }
                }
                None => {
                    let sum = ring.iter().fold(Vec3::new(0.0, 0.0, 0.0), |acc, p| {
                        acc + Vec3::new(p.x, p.y, p.z)
                    });
                    let c = sum / ring.len() as f64;
                    let s = Point3::new(c.x, c.y, c.z);
                    let Ok(e) = (ring[1] - ring[0]).normalized() else {
                        fuzz_stat(&base, "skipped degenerate edge");
                        return Ok(());
                    };
                    let dir = if *back { -normal } else { normal };
                    let mut pts = vec![s, s + dir * len.0];
                    if *turn {
                        pts.push(pts[1] + e * len.1);
                    }
                    length = path_length(&pts, false);
                    open = true;
                    let Ok(plane_normal) = normal.cross(e).normalized() else {
                        fuzz_stat(&base, "skipped degenerate frame");
                        return Ok(());
                    };
                    let plane = Plane::from_point_normal(s, plane_normal).expect("unit normal");
                    let Some(path) = ink_path(doc, &base, &frame, plane, &Ink::Chain(pts))? else {
                        return Ok(());
                    };
                    path
                }
            };
            length = length.max(1e-9);
            let stop_len = stop.map(|f| f * length);
            let opts = follow_opts(open, *twist, *end_scale);
            let non_similarity = frame
                .inst
                .is_some_and(|(_, p)| p.similarity_scale().is_none());
            let allow = Allow {
                follow: true,
                empty_path: stop_len.is_some_and(|x| x.abs() < 1e-6),
                // Only the loop path can miss the profile plane; the chain
                // leaves the face square to it.
                detached: path_face.is_some(),
                boolean: merges,
                grouped_operand: merges,
                lock: merges || frame.inst.is_some(),
                scale: non_similarity && stop_len.is_some(),
                face: true,
                ..Allow::default()
            };
            let ex = Expect {
                def: frame.def,
                consumes: merges.then_some(oid),
                // A face profile that does not merge leaves its solid alone.
                untouched: if merges { Vec::new() } else { vec![oid] },
                ..Expect::default()
            };
            let kind = if merges { "merge" } else { "new" };
            let route = if path_face.is_some() { "loop" } else { "chain" };
            let label = |f: &str| format!("{base}.{f}.{route}.{kind}");
            match (frame.inst, *entry % 2) {
                (None, 0) => {
                    run_follow(doc, &label("follow_me_face"), allow, &ex, None, |d| {
                        d.follow_me_face(oid, face, &path, stop_len)
                    })?;
                }
                (None, _) => {
                    run_follow(doc, &label("follow_me_face_with"), allow, &ex, None, |d| {
                        d.follow_me_face_with(oid, face, &path, stop_len, opts)
                    })?;
                }
                (Some((iid, _)), 0) => {
                    run_follow(
                        doc,
                        &label("follow_me_face_in_instance"),
                        allow,
                        &ex,
                        None,
                        |d| d.follow_me_face_in_instance(iid, oid, face, &path, stop_len),
                    )?;
                }
                (Some((iid, _)), _) => {
                    run_follow(
                        doc,
                        &label("follow_me_face_in_instance_with"),
                        allow,
                        &ex,
                        None,
                        |d| {
                            d.follow_me_face_in_instance_with(iid, oid, face, &path, stop_len, opts)
                        },
                    )?;
                }
            }
        }
        DocOp::ExtrudeFaceAsNew {
            inst,
            pose,
            obj_sel,
            face_sel,
            distance,
        } => {
            let base = format!(
                "ExtrudeFaceAsNew{}",
                if inst.is_some() { "/inst" } else { "" }
            );
            let Some((frame, objs)) = follow_frame(doc, &base, *inst, pose) else {
                return Ok(());
            };
            let Some(oid) = nth(&objs, *obj_sel) else {
                fuzz_stat(&base, "skipped no object");
                return Ok(());
            };
            let Some((face, _, _)) = pick_face(doc, oid, *face_sel) else {
                fuzz_stat(&base, "skipped no face with a loop");
                return Ok(());
            };
            // A curved or blend face has no one length under an uneven
            // pose; any other face, a flat one drawn on a curved wall
            // included, maps along its own normal.
            let (ambiguous, local) = match frame.inst {
                None => (false, *distance),
                Some((_, p)) => {
                    let obj = doc.object(oid).expect("live");
                    let f = &obj.faces()[face];
                    let curved = obj.blend_of_face(face).is_some()
                        || (f.surface.is_some() && !obj.is_flat_sub_face(face));
                    let mapped =
                        Document::map_world_distance_along_normal(&p, f.plane.normal(), *distance);
                    (
                        curved && p.similarity_scale().is_none(),
                        mapped.unwrap_or(*distance),
                    )
                }
            };
            let allow = Allow {
                extrude: true,
                tiny_distance: local.abs() < 1e-6,
                scale: ambiguous,
                face: true,
                ..Allow::default()
            };
            let ex = Expect {
                // The result is a top-level world object even from an
                // instance's member (it rides the pose into the world).
                untouched: vec![oid],
                ..Expect::default()
            };
            match frame.inst {
                None => {
                    run_follow(doc, &base, allow, &ex, None, |d| {
                        d.extrude_face_as_new_object(oid, face, *distance)
                    })?;
                }
                Some((iid, _)) => {
                    run_follow(doc, &base, allow, &ex, None, |d| {
                        d.extrude_face_as_new_object_in_instance(iid, oid, face, *distance)
                    })?;
                }
            }
        }
        _ => unreachable!("not a follow-me op"),
    }
    Ok(())
}

/// A seed box: lower corner, footprint size, height.
type BoxSeed = ((f64, f64), (f64, f64), f64);

/// One fuzz case: seed boxes, apply `ops` checking every invariant after
/// each, then unwind/replay the whole log twice (see the module docs).
fn run_doc_case(seeds: Vec<BoxSeed>, ops: Vec<DocOp>) -> Result<(), TestCaseError> {
    carry_oracle::reset();
    CASE_HAS_FOLLOW.with(|c| c.set(false));
    let mut doc = Document::new();
    doc.set_torture_mode(true);
    for ((x, y), (dx, dy), h) in seeds {
        add_box(&mut doc, x, y, dx, dy, h);
    }
    let mut materials = seed_materials(&mut doc);
    check_doc(&doc, 0, "seed")?;

    if std::env::var("FUZZ_TRACE").is_ok() {
        eprintln!("DOC CASE ops={ops:?}");
    }

    let mut open = Vec::new();
    for (step, op) in ops.iter().enumerate() {
        // The carry oracle's ops replace the document with one loaded from
        // bytes that hold probe data (or copy a node that carries some), so
        // the per-step snapshots below do not apply to them.
        if let DocOp::Probe(p) = op {
            if open.is_empty() {
                carry_oracle::apply_probe(&mut doc, p).map_err(|e| {
                    TestCaseError::fail(format!("step {step} ({op:?}): carry oracle: {e}"))
                })?;
                materials = doc.material_ids();
                check_doc(&doc, step, "probe")?;
                check_save_and_sketch_owners(&doc, &format!("step {step}"))?;
                check_persistence(&doc, &format!("step {step}"))?;
            }
            continue;
        }
        let detached_before = detached_snapshot(&doc);
        let target = op_target_sketch(&doc, op);
        let frozen = lock_oracle::frozen_snapshot(&doc);
        take_gesture();
        let mut rolled_back = false;
        if !apply_compound_op(&mut doc, step, op, &mut open, &mut rolled_back)?
            && !apply_doc_op(&mut doc, step, op, &materials)?
        {
            return Ok(());
        }
        // Only the compound ops roll back: a forward op never sets it.
        prop_assert!(
            !rolled_back || matches!(op, DocOp::EndCompound | DocOp::AbortCompound),
            "step {}: {:?} claims a rollback",
            step,
            op
        );
        // The lock oracle, for forward steps: undo, redo, and a rollback
        // to a compound's begin (an abort or a refused end, checked in
        // `apply_compound_op` against the state it began on) move between
        // accepted states.
        if !rolled_back && !matches!(op, DocOp::Undo | DocOp::Redo) {
            let kind = match op {
                DocOp::MakeUnique { .. } => lock_oracle::StepKind::MakeUnique,
                DocOp::Lock { locked: false, .. } | DocOp::UnlockAll => {
                    lock_oracle::StepKind::Unlock
                }
                _ => lock_oracle::StepKind::Edit,
            };
            lock_oracle::check_frozen_kept(&doc, &frozen, kind)
                .map_err(|e| TestCaseError::fail(format!("step {step} ({op:?}): {e}")))?;
        }
        let gesture = take_gesture();
        check_doc(&doc, step, "apply")?;
        check_blend_twins(&doc, step, op)?;
        check_detached_untouched(
            &doc,
            step,
            op,
            &detached_before,
            target,
            gesture.as_ref(),
            rolled_back,
        )?;
        check_save_and_sketch_owners(&doc, &format!("step {step}"))?;
        // Every committed state reopens: an op that left a face the
        // loader rejects would lose the user's file on the next save.
        check_persistence(&doc, &format!("step {step}"))?;
        // The masked branch: load as a build that does not know the probe
        // features, apply the next ops there, save, load unmasked.
        carry_oracle::check_branch(&doc, &mut |m| {
            let mats = m.material_ids();
            let next = ops.iter().skip(step + 1).filter(|o| {
                !matches!(
                    o,
                    DocOp::Probe(_)
                        | DocOp::Undo
                        | DocOp::Redo
                        | DocOp::BeginCompound
                        | DocOp::EndCompound
                        | DocOp::AbortCompound
                        | DocOp::CoalescedAttr { .. }
                )
            });
            for (k, next) in next.take(2).enumerate() {
                apply_doc_op(m, step + 1 + k, next, &mats).map_err(|e| format!("{e}"))?;
            }
            Ok(())
        })
        .map_err(|e| TestCaseError::fail(format!("step {step} ({op:?}): carry oracle: {e}")))?;
    }

    // Close what the ops left open, innermost first, so the round-trip
    // below unwinds a history no compound is holding.
    while let Some(OpenCompound { token, begin, .. }) = open.pop() {
        match doc.end_compound(token) {
            Ok(_) => {}
            Err(e) if is_end_refusal(&e) => {
                check_rolled_back_to(&doc, &begin, ops.len(), "a refused compound end")?;
            }
            Err(e) => return Err(TestCaseError::fail(format!("closing compounds: {e}"))),
        }
    }
    check_doc(&doc, ops.len(), "close")?;
    check_persistence(&doc, "post-sequence")?;

    // Unwind the whole document log, replay it, and do both again; the
    // first replay must reproduce what redoing just the steps the ops left
    // undone gives, both ends of the second cycle must reproduce the
    // first's, and every
    // undo/redo must succeed (rule 9), with the single tolerated
    // exception of the `UnbuildPushPull` gap — `Ok(false)` means it fired
    // and the round-trip is abandoned for this case (the document stays
    // valid, but the log can no longer unwind past the refused inverse).
    // Fingerprints, not save bytes: baked-transform and sweep round-trips
    // carry ulp noise, which the fingerprint's quantization absorbs and
    // byte comparison would not.
    let unwind = |doc: &mut Document, label: &str| -> Result<bool, TestCaseError> {
        let mut n = 0usize;
        while doc.can_undo() {
            match doc.undo() {
                Ok(_) => {}
                Err(e) if is_known_inverse_guard_gap(doc, &e, false) => {
                    note_round_trip("abandoned in unwind");
                    return Ok(false);
                }
                Err(e) => {
                    return Err(TestCaseError::fail(format!("{label}, undo #{n}: {e}")));
                }
            }
            check_doc(doc, n, label)?;
            check_save_and_sketch_owners(doc, &format!("{label} #{n}"))?;
            n += 1;
        }
        Ok(true)
    };
    let replay = |doc: &mut Document, label: &str| -> Result<bool, TestCaseError> {
        let mut n = 0usize;
        while doc.can_redo() {
            match doc.redo() {
                Ok(_) => {}
                Err(e) if is_known_inverse_guard_gap(doc, &e, true) => {
                    note_round_trip("abandoned in replay");
                    return Ok(false);
                }
                Err(e) => {
                    return Err(TestCaseError::fail(format!("{label}, redo #{n}: {e}")));
                }
            }
            check_doc(doc, n, label)?;
            check_save_and_sketch_owners(doc, &format!("{label} #{n}"))?;
            n += 1;
        }
        Ok(true)
    };

    // The ops interleave undo and redo, so the state they leave can have
    // steps pending on the redo stack; a full replay redoes those too.
    // Redoing them on a copy gives the state the full cycle must match,
    // without going through a full unwind.
    let mut built = doc.clone();
    if !replay(&mut built, "pending redo")? {
        return Ok(());
    }
    let built_print = doc_fingerprint(&built);
    drop(built);

    if !unwind(&mut doc, "first unwind")? {
        return Ok(());
    }
    let empty_print = doc_fingerprint(&doc);

    if !replay(&mut doc, "first replay")? {
        return Ok(());
    }
    let maximal_print = doc_fingerprint(&doc);
    prop_assert_eq!(
        &maximal_print,
        &built_print,
        "the first full redo did not reproduce the state the ops built"
    );
    check_persistence(&doc, "maximal")?;

    if !unwind(&mut doc, "second unwind")? {
        return Ok(());
    }
    prop_assert_eq!(
        doc_fingerprint(&doc),
        empty_print,
        "second full undo did not reproduce the fully-unwound state"
    );

    if !replay(&mut doc, "second replay")? {
        return Ok(());
    }
    prop_assert_eq!(
        doc_fingerprint(&doc),
        maximal_print,
        "second full redo did not reproduce the maximal state"
    );
    note_round_trip("complete");
    Ok(())
}

/// Wireframe faces §16 R34: the harness check keeps a detached gesture's
/// own drawing. A detached post on the plane x = 1, lying on the ground from
/// (1, -1) to (1, 3); then a ground detached Rectangle (1, 0)-(2, 1) whose
/// side x = 1 runs along the post, sharing no end with it. The post is no
/// part of the Rectangle's connected set, and the Rectangle keeps all four
/// sides (one face), so `check_detached_untouched` holds; a build that lost
/// the side along the post fails it.
#[test]
fn a_side_drawn_along_a_stray_post_is_kept_under_the_harness() {
    let mut doc = Document::new();
    doc.set_torture_mode(true);
    let (lo, hi) = (Point3::new(1.0, -1.0, 0.0), Point3::new(1.0, 3.0, 0.0));
    let wall = Plane::from_point_normal(lo, Vec3::new(1.0, 0.0, 0.0)).expect("unit normal");
    doc.draft_detached_new(wall, None, "Post", |w| w.add_segment(lo, hi).map(|_| ()))
        .expect("the post lowers");
    let op = DocOp::DrawDetached {
        obj_sel: 0,
        face_sel: 0,
        ground: true,
        circle: false,
        a: (2, 0),
        b: (2, 2),
        segments: 24,
    };
    let before = detached_snapshot(&doc);
    take_gesture();
    apply_draw_detached(&mut doc, 0, 0, 0, true, false, (2, 0), (2, 2), 24)
        .expect("the Rectangle lowers");
    let gesture = take_gesture().expect("the draw recorded its gesture");
    check_detached_untouched(&doc, 0, &op, &before, None, Some(&gesture), false)
        .expect("the side along the post is kept and the post untouched");
}

/// Seed `0452ee2a`, replayed under every harness invariant: a ground
/// circle lent, curve and all (§16 R30), to an ordinary draft on a box's
/// underside, where a Line starts on the exact circle inside a facet. The
/// lifted facet bent to that point and the draft was refused as touching a
/// boundary edge. The minimized spec is
/// `a_line_from_a_lent_circles_point_leaves_the_circle_whole` in
/// `cell_solid_specs.rs`.
#[test]
fn seed_0452ee2a_a_line_from_a_lent_circles_point() {
    let rect = |a: (i32, i32), b: (i32, i32)| DocOp::DrawDetached {
        obj_sel: 0,
        face_sel: 0,
        ground: false,
        circle: false,
        a,
        b,
        segments: 24,
    };
    let ops = vec![
        rect((1, 2), (5, 5)),
        rect((0, 0), (1, 1)),
        rect((0, 0), (1, 1)),
        DocOp::EditDetached {
            sk_sel: 9_248_708_117_396_948_472,
            mode: 0,
            sel: 0,
            d: (-5, -5),
        },
        DocOp::ExtrudeDetached {
            sk_sel: 12_972_457_934_127_434_838,
            reg_sel: 0,
            distance: 1.248_144_368_094_599,
        },
        DocOp::DrawCircleOnGround {
            cx: 15,
            cy: 0,
            r: 3,
            segments: 25,
        },
        DocOp::Draft {
            obj_sel: 0,
            face_sel: 9_161_544_369_431_051_388,
            ground: false,
            shape: 2,
            a: (9, -1),
            b: (1, 1),
            sel: 0,
            segments: 24,
        },
    ];
    run_doc_case(vec![], ops).expect("the seed's case holds");
}

/// Seed `20f22110`, replayed under every harness invariant: a detached
/// circle offset in, re-faceted, and offset back out leaves two circle
/// chains on one exact circle; moving the whole drawing in its own context
/// bent facets of one chain out to the other's corners, and the gesture's
/// own segments were lost (§16 R34). The minimized spec is
/// `moving_two_chains_on_one_circle_keeps_every_facet` in `sketch.rs`.
#[test]
fn seed_20f22110_edit_detached_after_offsets_and_a_merge() {
    let ops = vec![
        DocOp::DrawDetached {
            obj_sel: 0,
            face_sel: 0,
            ground: false,
            circle: true,
            a: (7, 2),
            b: (6, 1),
            segments: 25,
        },
        DocOp::OffsetRegion {
            sk_sel: 0,
            reg_sel: 0,
            dist_sel: 760_871_388_233_000_891,
        },
        DocOp::RefacetCurve {
            sk_sel: 0,
            curve_sel: 667_353_544_395_616_109,
            segments: 31,
        },
        DocOp::OffsetRegion {
            sk_sel: 0,
            reg_sel: 1_882_058_702_315_742_467,
            dist_sel: 12_029_251_268_121_217_670,
        },
        DocOp::DrawDetached {
            obj_sel: 0,
            face_sel: 0,
            ground: false,
            circle: false,
            a: (0, 0),
            b: (1, 1),
            segments: 24,
        },
        DocOp::Undo,
        DocOp::MoveSketchVertex {
            sk_sel: 0,
            v_sel: 3_748_611_489_451_912_353,
            mode: 0,
            target_sel: 914_856_823_178_011_550,
            dx: 0,
            dy: 0,
        },
        DocOp::EditDetached {
            sk_sel: 660_450_047_784_456_541,
            mode: 0,
            sel: 11_266_214_692_846_234_133,
            d: (-5, -2),
        },
    ];
    run_doc_case(vec![], ops).expect("the seed's case holds");
}

/// KB-22, the fuzzer's original seed: a sketch drawn into a definition
/// (by a refused in-instance Follow Me) while its `delete_definition` sat
/// undone on the redo stack made `save()` panic on the redo. The minimized
/// spec lives in `definition_delete_undo_specs.rs`; this replays the exact
/// case under every harness invariant.
#[test]
fn kb22_save_after_redoing_a_definition_delete() {
    let seeds: Vec<BoxSeed> = vec![
        (
            (-5.7950551958729335, -3.9242074461820176),
            (1.9773289823311382, 1.8691345160206931),
            1.127080679912591,
        ),
        (
            (-2.9851796139686115, 0.8923326424736255),
            (1.4053546085447017, 2.05801571414664),
            0.6467165493011736,
        ),
        (
            (-0.7605684166980339, 1.9920919085928452),
            (4.683170220651774, 1.9623960650445467),
            4.109616389142183,
        ),
    ];
    let ops = vec![
        DocOp::Undo,
        DocOp::AddLinearDimension {
            obj_sel: 7004580106481675702,
            v_a: 827558879587809830,
            v_b: 10900233935612383634,
            offset: (-3.1734708095408712, -4.261111886731595, -3.600808611614945),
        },
        DocOp::MakeComponent {
            node_sel: 10689752944661742954,
        },
        DocOp::DeleteDefinition {
            comp_sel: 14005115186812097118,
        },
        DocOp::AddRadialDimension {
            obj_sel: 14451272870395314874,
            v_sel: 4746832276610707069,
            radius: 0.3718003241348433,
            leader: (7.348305143132818, 0.26421970565703307, -1.573646005427876),
        },
        DocOp::PlaceInstance {
            comp_sel: 15399635707428390039,
            axis: (
                0.7764453856001974,
                -0.7897148451646767,
                -0.41544960718106744,
            ),
            angle: 2.4295502668537754,
            scale: Vec3::new(2.4713741962902827, 1.4709511129002013, 2.3926172376292794),
            offset: (5.677597158460211, -7.764147646974772, -3.452170459670012),
        },
        DocOp::Undo,
        DocOp::PlaceInstance {
            comp_sel: 8879482871949261076,
            axis: (
                -0.29419302784396073,
                -0.20032373423046143,
                -0.2077593077523247,
            ),
            angle: 0.5915691299998936,
            scale: Vec3::new(2.3321617982776313, 2.3321617982776313, 2.3321617982776313),
            offset: (-1.6532238151952883, 0.9951831924552207, -2.9806115608068953),
        },
        DocOp::DefOp {
            comp_sel: 11882322038670728699,
            member_sel: 13421546395919311841,
            face_sel: 9582150626024753920,
            distance: 2.4044418853681666,
        },
        DocOp::Undo,
        DocOp::SetFaceUvFrame {
            obj_sel: 5908377362997804141,
            face_sel: 7753915013767089619,
            frame_sel: 5699336088435063196,
        },
        DocOp::FollowMeAroundMemberFaceInInstance {
            inst_sel: 13900433402026004742,
            member_sel: 623422252848888087,
            face_sel: 3873899750457946790,
            stop_len: Some(2.349734431957779),
        },
    ];
    run_doc_case(seeds, ops).expect("KB-22 replay holds every invariant");
}

/// KB-30: two coincident unit boxes intersected, then a sketch owned on the
/// result, a crossing loop, Make Component and a member transform. The
/// validator reported an object-owned sketch lying on no face of its owner
/// (I8).
#[test]
fn kb30_sketch_on_face_after_coincident_intersect() {
    let seeds: Vec<BoxSeed> = vec![((0.0, 0.0), (1.0, 1.0), 0.5), ((0.0, 0.0), (1.0, 1.0), 0.5)];
    let ops = vec![
        DocOp::Boolean {
            kind: 2,
            a_sel: 0,
            b_sel: 0,
        },
        DocOp::OwnSketch {
            obj_sel: 0,
            face_sel: 7825113691772547323,
            turn: 0.0,
        },
        DocOp::CrossingLoop {
            obj_sel: 0,
            face_sel: 3933536894228226167,
            side: 0,
            ts: (0.0, 0.7176536165147582),
            frac: 0.1,
            circle: false,
            from_inside: false,
        },
        DocOp::MakeComponent { node_sel: 0 },
        DocOp::TransformDefMember {
            inst_sel: 0,
            member_sel: 0,
            axis: (0.0, 0.0, -0.7628613740878377),
            angle: 0.0,
            scale: Vec3::new(0.3, 0.3, 0.3),
            offset: (-2.3523967960678642, 0.0, 0.0),
        },
    ];
    run_doc_case(seeds, ops).expect("KB-30 replay holds every invariant");
}

/// A tapered box, a circle tangent to one of its faces' edges, then a
/// push/pull: the object validated in memory, yet `load(save(doc))`
/// refused with "dangling handle: half-edge edge".
#[test]
fn save_after_push_pull_of_a_tangent_circle_on_a_tapered_box_loads() {
    let seeds: Vec<BoxSeed> = vec![
        ((0.0, 0.0), (1.0, 1.0), 0.5),
        (
            (0.0, -1.405756466475738),
            (3.188385948362555, 5.291538450780271),
            0.9656615024837073,
        ),
    ];
    let ops = vec![
        DocOp::Deform {
            obj_sel: 1335302375083205623,
            mode: 2,
            amount_frac: 0.5696025927314007,
        },
        DocOp::TangentCircle {
            obj_sel: 1611971181606782827,
            face_sel: 10638141474911845291,
            side: 2371872781933188956,
            t: 0.6312504704238264,
            frac: 0.8107193887646101,
            twin: false,
        },
        DocOp::PushPull {
            obj_sel: 3625570681064811683,
            face_sel: 2189684341552142772,
            distance: 2.8902503926332503,
        },
    ];
    run_doc_case(seeds, ops).expect("the saved document loads");
}

/// KB-34: a circle tangent to a box's edge, then a face split. Redoing the
/// split after a full unwind refused with "cut path crosses itself or
/// grazes the boundary".
#[test]
fn kb34_redo_split_after_tangent_circle() {
    let seeds: Vec<BoxSeed> = vec![
        ((0.0, 0.0), (1.0, 1.0), 0.5),
        ((0.0, 0.0), (1.0, 1.0), 0.5),
        ((0.0, 0.0), (1.0, 1.0), 2.7131479042599187),
    ];
    let ops = vec![
        DocOp::TangentCircle {
            obj_sel: 3078489218597910833,
            face_sel: 15043238798366512228,
            side: 15568592410549646645,
            t: 0.6808869321157451,
            frac: 0.2,
            twin: false,
        },
        DocOp::SplitFace {
            obj_sel: 2386591658481364397,
            face_sel: 11787325478549280132,
            edge_a: 3815206797068229728,
            edge_b: 8241556265330311875,
            ta: 0.6801022240073851,
            tb: 0.3464279946365581,
        },
    ];
    run_doc_case(seeds, ops).expect("KB-34 replay holds every invariant");
}

/// A tangent circle on a box, the box made a component, its definition
/// member deformed (its face triangulated with soft edges, some ending on
/// the circle's vertices), then the circle moved off the face in a draft.
/// Moving it away leaves those soft edges hanging, and the face re-trace
/// refused (`SharedChainDisconnected`). A soft seam left hanging carries
/// no geometry on the planar face, so the draft removes it with the
/// drawing and commits.
#[test]
fn draft_after_deform_of_a_tangent_circle_component() {
    let seeds: Vec<BoxSeed> = vec![
        ((0.0, 0.0), (1.0, 1.0), 0.5),
        ((0.0, 0.0), (1.0, 4.799387276188647), 0.5),
    ];
    let ops = vec![
        DocOp::TangentCircle {
            obj_sel: 5051262289570015841,
            face_sel: 4700139125940671488,
            side: 1705099914020460835,
            t: 0.2,
            frac: 0.2,
            twin: false,
        },
        DocOp::MakeComponent {
            node_sel: 9706830679354215332,
        },
        DocOp::Deform {
            obj_sel: 0,
            mode: 1,
            amount_frac: 0.05,
        },
        DocOp::Draft {
            obj_sel: 0,
            face_sel: 7364512011690746,
            ground: false,
            shape: 4,
            a: (0, 0),
            b: (1, 1),
            sel: 0,
            segments: 24,
        },
    ];
    run_doc_case(seeds, ops).expect("the draft replay holds every invariant");
}

/// A tangent circle drawn over two imprints and a loop bridging them,
/// clipped by them, then merged into the face around it across its arc:
/// the arc runs through the rim vertex where the hole touches the face's
/// outline. Undoing the merge replayed one cut through that boundary vertex
/// and refused ("path point is not on the face"). The minimized spec lives
/// in `tangent_loop_specs.rs`; this replays the exact case under every
/// harness invariant.
#[test]
fn merge_of_a_clipped_tangent_disc_unwinds() {
    let seeds: Vec<BoxSeed> = vec![
        ((0.0, 0.0), (2.2346752169091917, 1.0), 3.276568943736587),
        ((0.0, 0.0), (1.0, 1.0), 0.5),
        ((0.0, -3.507174267747308), (1.0, 1.0), 0.5),
    ];
    let ops = vec![
        DocOp::SliceDefMember {
            inst_sel: 66360466712461141,
            member_sel: 6596232982742202595,
            origin: (0.25223245092388275, -6.952412369336496, -0.7718551660407071),
            direction: (
                -0.07185658133522942,
                -0.6647107021629067,
                -0.45456653437751626,
            ),
        },
        DocOp::BridgeLoop {
            obj_sel: 1354774533126141447,
            face_sel: 4288230138990121280,
            ts: (0.15190935456390073, 0.8690961128556175),
            frac: 0.963971482904148,
            circle: false,
        },
        DocOp::Duplicate {
            obj_sel: 4165769603963804333,
            offset: (4.536789387423562, 6.760316351437082, -1.1763973855480325),
        },
        DocOp::Undo,
        DocOp::TangentCircle {
            obj_sel: 14941672070845138833,
            face_sel: 3591855991437777439,
            side: 9786374422185185391,
            t: 0.5028176080342001,
            frac: 0.3829567238869083,
            twin: false,
        },
        DocOp::MergeCoplanar {
            obj_sel: 3269655902696552490,
            edge_sel: 5049629487782488163,
            from_features: false,
        },
    ];
    run_doc_case(seeds, ops).expect("the clipped-disc merge unwinds and replays");
}

/// Two imprints, a strip flush between them, and its line deleted (a merge
/// across two runs), then a blend of any edge at any of several sizes: the
/// sweep never gets `BlendDegenerate` (the harness's Blend arm fails on it)
/// and every result is a valid solid. Where a size would carry the blend
/// past the merged face's holes the engine names the imprint as the limit.
#[test]
fn a_blend_after_a_merge_across_two_runs_builds_or_names_its_limit() {
    for top in [false, true] {
        for ts in [(0.0, 0.0), (0.5, 0.5), (1.0, 1.0)] {
            for pick in 0..24usize {
                for radius_frac in [0.05, 0.4, 0.8, 1.0] {
                    let seeds: Vec<BoxSeed> = vec![
                        ((0.0, 0.0), (1.0, 1.0), 0.5),
                        ((0.0, 0.0), (1.0, 1.0), 0.5),
                        (
                            (2.867415909918617, 0.0),
                            (2.57007613472689, 1.6372791093210675),
                            0.5,
                        ),
                    ];
                    let ops = vec![
                        DocOp::MultiRunMerge {
                            obj_sel: 1681045913922865655,
                            face_sel: 9004898613229186253,
                            ts,
                            top,
                        },
                        DocOp::Blend {
                            obj_sel: 6724422547958988620,
                            pick,
                            radius_frac,
                            logical: pick % 2 == 0,
                        },
                    ];
                    run_doc_case(seeds, ops).unwrap_or_else(|e| {
                        panic!("top={top} ts={ts:?} pick={pick} frac={radius_frac}: {e:?}")
                    });
                }
            }
        }
    }
}

proptest! {
    /// Random document-op sequences keep every visible object valid, survive
    /// save/load, and the document log unwinds and replays reproducibly.
    #[test]
    fn document_sequences_preserve_invariants_and_roundtrip(
        seeds in proptest::collection::vec(
            ((-6.0..6.0f64, -6.0..6.0f64), (1.0..6.0f64, 1.0..6.0f64), 0.5..5.0f64),
            2..4,
        ),
        ops in proptest::collection::vec(arb_doc_op(), 1..14),
    ) {
        run_doc_case(seeds, ops)?;
    }

    /// World-sketch-focused sequences: longer runs of ground drawing, island
    /// and vertex moves, erasing, offsetting, and re-faceting, interleaved
    /// with undo/redo, over a document that starts with sketch-extruded
    /// boxes. Every invariant of the general harness applies, plus: every
    /// sketch region profiles (or is a pinch) and every save/load/save is
    /// byte-identical.
    #[test]
    fn world_sketch_sequences_preserve_invariants_and_roundtrip(
        seeds in proptest::collection::vec(
            ((-6.0..6.0f64, -6.0..6.0f64), (1.0..6.0f64, 1.0..6.0f64), 0.5..5.0f64),
            0..2,
        ),
        ops in proptest::collection::vec(arb_world_sketch_op(), 2..24),
    ) {
        run_doc_case(seeds, ops)?;
    }
}

/// The case count of the carry-oracle test: proptest's own variable when set,
/// else 128 (each step also runs the masked branch).
fn carry_cases() -> u32 {
    std::env::var("PROPTEST_CASES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(128)
}

fn arb_carry_case() -> impl Strategy<Value = (Vec<BoxSeed>, Vec<DocOp>)> {
    (
        proptest::collection::vec(
            (
                (-6.0..6.0f64, -6.0..6.0f64),
                (1.0..6.0f64, 1.0..6.0f64),
                0.5..5.0f64,
            ),
            2..4,
        ),
        proptest::collection::vec(
            prop_oneof![
                3 => arb_doc_op(),
                2 => carry_oracle::arb_probe_op().prop_map(DocOp::Probe),
            ],
            3..16,
        ),
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(carry_cases()))]

    /// Probe-dense sequences: the carry oracle (D29) with two in five of the
    /// ops writing, clearing, touching or copying newer data, over the ordinary ops.
    #[test]
    fn carried_data_survives_exactly_as_the_design_says(case in arb_carry_case()) {
        run_doc_case(case.0, case.1)?;
    }
}

/// The reduced stream of the previous-release gate (W6): runs only when
/// `HEW_CARRY_GATE_OUT` names a directory, then writes every file the
/// carry oracle saved to it. `HEW_CARRY_GATE_CASES` sets the case count.
#[test]
fn carry_gate_stream() {
    let Some(cases) = carry_oracle::gate_cases() else {
        return;
    };
    let mut runner = proptest::test_runner::TestRunner::new(ProptestConfig {
        cases,
        failure_persistence: None,
        ..ProptestConfig::default()
    });
    runner
        .run(&arb_carry_case(), |case| run_doc_case(case.0, case.1))
        .unwrap();
}

/// The same root cause through an erase: a tangent circle on a box, the
/// box deformed (its face triangulated with soft edges, some ending on the
/// circle's vertices), then the circle erased whole as a topology drawing
/// unit. The erase leaves those soft edges hanging and the face re-trace
/// refused; the harness requires a topology unit to erase whole, and it
/// does: the hanging soft seams go with it.
#[test]
fn erase_of_a_tangent_circle_on_a_deformed_face() {
    let seeds: Vec<BoxSeed> = vec![
        ((0.0, 0.0), (1.0, 1.0), 0.5),
        ((0.0, 0.0), (1.0, 2.4132880624594963), 0.5),
    ];
    let ops = vec![
        DocOp::TangentCircle {
            obj_sel: 2059041234277821091,
            face_sel: 709351749800146806,
            side: 802807580596839867,
            t: 0.6010879176008542,
            frac: 0.2,
            twin: false,
        },
        DocOp::Deform {
            obj_sel: 2531821312719452809,
            mode: 0,
            amount_frac: 0.05,
        },
        DocOp::MergeCoplanar {
            obj_sel: 1021169033968718305,
            edge_sel: 0,
            from_features: true,
        },
    ];
    run_doc_case(seeds, ops).expect("the circle erases whole");
}

/// Seed `3e7d75b8`: an undo inside an open compound, then a lock, then the
/// compound's end. The undo disturbs the compound, so the end refuses
/// typed (`TransactionHistoryDisturbed`) and restores the document as it
/// was at the compound's begin, where the box was not locked yet. That
/// refusal is the compound's abort, a move back to an accepted state, not
/// a forward step that unlocked a node.
#[test]
fn a_refused_compound_end_rolls_back_a_lock_set_inside_it() {
    let seeds: Vec<BoxSeed> = vec![((0.0, 0.0), (1.0, 1.0), 0.5), ((0.0, 0.0), (1.0, 1.0), 0.5)];
    let ops = vec![
        DocOp::BeginCompound,
        DocOp::Undo,
        DocOp::Lock {
            node_sel: 0,
            locked: true,
        },
        DocOp::EndCompound,
    ];
    run_pinned(seeds, ops, 1).expect("a refused compound end restores its begin state");
}

/// Seed `cc755250`: a detached circle, then a compound that removes an
/// edge from its sketch and is aborted. The abort restores the document
/// to the compound's begin, so the sketch is its pre-compound self again;
/// that is a move back to an accepted state, not a forward step that
/// changed a detached sketch the op did not target.
#[test]
fn an_aborted_compound_rolls_back_a_detached_sketch_edit_inside_it() {
    let seeds: Vec<BoxSeed> = vec![((0.0, 0.0), (1.0, 1.0), 0.5), ((0.0, 0.0), (1.0, 1.0), 0.5)];
    let ops = vec![
        DocOp::DrawDetached {
            obj_sel: 0,
            face_sel: 16986798263992419618,
            ground: false,
            circle: true,
            a: (2, 0),
            b: (1, 1),
            segments: 24,
        },
        DocOp::BeginCompound,
        DocOp::RemoveSketchEdge {
            sk_sel: 0,
            edge_sel: 0,
        },
        DocOp::AbortCompound,
    ];
    run_pinned(seeds, ops, 1).expect("an abort restores its begin state");
}

/// Whether the pinned replays below rolled back: a rollback step must
/// have really happened, or the case would pass without testing it.
fn run_pinned(seeds: Vec<BoxSeed>, ops: Vec<DocOp>, rollbacks: usize) -> Result<(), TestCaseError> {
    ROLLBACKS.with(|r| r.set(0));
    run_doc_case(seeds, ops)?;
    let got = ROLLBACKS.with(std::cell::Cell::get);
    prop_assert_eq!(got, rollbacks, "rolled-back steps");
    Ok(())
}

/// The rollback check has teeth: it passes on the begin record itself and
/// fails on each of the undo depth, the redo depth and the state hash, and
/// on a real edit made since.
#[test]
fn the_rollback_check_fails_on_each_difference() {
    let mut doc = Document::new();
    add_box(&mut doc, 0.0, 0.0, 1.0, 1.0, 0.5);
    let begin = BeginRecord::of(&doc);
    check_rolled_back_to(&doc, &begin, 0, "test").expect("the begin state itself passes");
    for off in [
        BeginRecord {
            undo_depth: begin.undo_depth + 1,
            ..begin
        },
        BeginRecord {
            redo_depth: begin.redo_depth + 1,
            ..begin
        },
        BeginRecord {
            state_hash: begin.state_hash ^ 1,
            ..begin
        },
    ] {
        assert!(check_rolled_back_to(&doc, &off, 0, "test").is_err());
    }
    add_box(&mut doc, 3.0, 0.0, 1.0, 1.0, 0.5);
    assert!(check_rolled_back_to(&doc, &begin, 0, "test").is_err());
    doc.undo().expect("undoes");
    assert!(
        check_rolled_back_to(&doc, &begin, 0, "test").is_err(),
        "an undo leaves a redo entry the begin did not have"
    );
}

/// Seed `97eca029`: Make Unique, a solid drawn into the private copy, undo,
/// then another edit. The full unwind and replay redid the Make Unique by
/// revealing every member its definition listed, the undone and discarded
/// solid included. The direct spec is
/// `redo_of_make_unique_does_not_revive_an_undone_member` in
/// `make_unique_by_path_specs.rs`.
#[test]
fn redo_of_make_unique_keeps_an_undone_drawing_hidden() {
    let seeds: Vec<BoxSeed> = vec![((0.0, 0.0), (1.0, 1.0), 0.5); 3];
    let ops = vec![
        DocOp::MakeComponent { node_sel: 0 },
        DocOp::MakeUnique { inst_sel: 0 },
        DocOp::DrawAndExtrudeInInstance {
            inst_sel: 0,
            distance: -1.7089160225959565,
        },
        DocOp::Undo,
        DocOp::PaintFace {
            obj_sel: 0,
            face_sel: 0,
            mat_sel: 0,
        },
    ];
    run_doc_case(seeds, ops).expect("the full replay reproduces the built state");
}

/// Wireframe faces §16 R34: a detached draw that takes a line from another
/// detached sketch reports that sketch beside the new one.
#[test]
fn a_detached_draw_that_takes_a_line_reports_both_sketches() {
    use DocOp::*;
    run_doc_case(
        vec![],
        vec![
            DrawDetached {
                obj_sel: 0,
                face_sel: 0,
                ground: false,
                circle: false,
                a: (12, 5),
                b: (3, 4),
                segments: 24,
            },
            MoveSketchVertex {
                sk_sel: 0,
                v_sel: 13178451371695874650,
                mode: 1,
                target_sel: 10412507387442398495,
                dx: 0,
                dy: 0,
            },
            ExtrudeDetached {
                sk_sel: 0,
                reg_sel: 0,
                distance: 1.6477944019153148,
            },
            FrozenFaceDraft {
                obj_sel: 0,
                face_sel: 13975555966102896859,
                circle: false,
                a: (-1, 0),
                b: (1, 1),
                segments: 24,
            },
        ],
    )
    .expect("the first case holds");
    run_doc_case(
        vec![],
        vec![
            DrawDetached {
                obj_sel: 0,
                face_sel: 0,
                ground: false,
                circle: false,
                a: (0, 11),
                b: (1, 1),
                segments: 24,
            },
            MoveIsland {
                sk_sel: 0,
                isl_sel: 0,
                dx: 0,
                dy: -4,
            },
            ExtrudeDetached {
                sk_sel: 0,
                reg_sel: 0,
                distance: 1.770365370501999,
            },
            DrawDetached {
                obj_sel: 0,
                face_sel: 13692423502316990186,
                ground: false,
                circle: false,
                a: (0, 0),
                b: (1, 1),
                segments: 24,
            },
            EditDetached {
                sk_sel: 0,
                mode: 1,
                sel: 3601850649199897365,
                d: (0, 0),
            },
            DrawDetached {
                obj_sel: 0,
                face_sel: 0,
                ground: true,
                circle: false,
                a: (0, 7),
                b: (1, 1),
                segments: 24,
            },
        ],
    )
    .expect("the second case holds");
}

/// The second sketch a detached draw reports is excused only as the donor
/// of a take, and the take is still held to R34: here a rectangle's side
/// overlaps part of a line it shares no end with, and the kernel takes the
/// overlap, a known defect the harness must keep seeing.
#[test]
fn a_take_from_a_line_the_draw_does_not_reach_still_fails() {
    use DocOp::*;
    let err = run_doc_case(
        vec![((0.0, 0.0), (1.0, 1.0), 0.5)],
        vec![
            DrawDetached {
                obj_sel: 0,
                face_sel: 951107744752052040,
                ground: false,
                circle: false,
                a: (0, 3),
                b: (1, 5),
                segments: 24,
            },
            MoveSketchVertex {
                sk_sel: 0,
                v_sel: 5400831573724030330,
                mode: 0,
                target_sel: 9034087841919368684,
                dx: 0,
                dy: 0,
            },
            DrawDetached {
                obj_sel: 0,
                face_sel: 15109808982419437859,
                ground: false,
                circle: false,
                a: (1, 0),
                b: (3, 1),
                segments: 24,
            },
        ],
    )
    .expect_err("R34 1 holds");
    assert!(
        err.to_string().contains("does not reach changed (R34 1)"),
        "{err}"
    );
}

/// A reported sketch that gave up nothing is not excused, nor is a third.
#[test]
fn a_draw_may_report_only_a_donor_beside_its_new_sketch() {
    let mut doc = Document::new();
    let ground = Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("unit normal");
    let line = |doc: &mut Document, y: f64| {
        let (a, b) = (Point3::new(0.0, y, 0.0), Point3::new(1.0, y, 0.0));
        doc.draft_detached_new(ground, None, "Line", |w| w.add_segment(a, b).map(|_| ()))
            .expect("the line lowers")
            .0
            .sketches[0]
    };
    let (a, b) = (line(&mut doc, 0.0), line(&mut doc, 2.0));
    let before = detached_snapshot(&doc);
    let new = line(&mut doc, 4.0);
    assert_eq!(new_sketch_of_draw(&doc, &before, &[new]), Ok(new));
    let err = new_sketch_of_draw(&doc, &before, &[new, a]).expect_err("nothing taken");
    assert!(err.contains("took no line"), "{err}");
    for s in [a, b] {
        let edge = doc.sketch(s).expect("live").edges().keys().next();
        let sk = doc.sketch_mut(s).expect("live");
        sk.remove_edge(edge.expect("one edge")).expect("removes");
    }
    assert_eq!(new_sketch_of_draw(&doc, &before, &[a, new]), Ok(new));
    assert!(new_sketch_of_draw(&doc, &before, &[new, a, b]).is_err());
    assert!(new_sketch_of_draw(&doc, &before, &[a]).is_err());

    // A sketch that is gone gave a line only if it had one.
    let gone = line(&mut doc, 6.0);
    let full = doc.sketch(gone).expect("live").clone();
    let mut empty = full.clone();
    let edge = empty.edges().keys().next();
    empty.remove_edge(edge.expect("one edge")).expect("removes");
    doc.undo().expect("the last line undoes");
    assert!(doc.sketch(gone).is_none());
    assert_eq!(
        new_sketch_of_draw(&doc, &[(gone, full)], &[new, gone]),
        Ok(new)
    );
    let err = new_sketch_of_draw(&doc, &[(gone, empty)], &[new, gone]).expect_err("no edge");
    assert!(err.contains("took no line"), "{err}");
}

/// Wireframe faces §16 R34 (4): a side the edited sketch already held along
/// another sketch's loose line was not made by the edit, so no take was
/// due when the edit splits its face.
#[test]
fn an_edit_owes_no_take_for_a_side_its_sketch_already_held() {
    use DocOp::*;
    run_doc_case(
        vec![],
        vec![
            DrawDetached {
                obj_sel: 0,
                face_sel: 0,
                ground: false,
                circle: false,
                a: (8, 8),
                b: (3, 2),
                segments: 24,
            },
            MoveIsland {
                sk_sel: 0,
                isl_sel: 0,
                dx: 3,
                dy: 1,
            },
            DrawDetached {
                obj_sel: 0,
                face_sel: 0,
                ground: false,
                circle: false,
                a: (13, 5),
                b: (1, 6),
                segments: 24,
            },
            EditDetached {
                sk_sel: 14147820660507568746,
                mode: 1,
                sel: 13704586665655055163,
                d: (0, 0),
            },
            EditDetached {
                sk_sel: 1036941879710295889,
                mode: 2,
                sel: 200960750355468952,
                d: (1, 0),
            },
        ],
    )
    .expect("the first case holds");
    run_doc_case(
        vec![],
        vec![
            DrawDetached {
                obj_sel: 0,
                face_sel: 0,
                ground: false,
                circle: false,
                a: (1, 8),
                b: (5, 1),
                segments: 24,
            },
            EditDetached {
                sk_sel: 0,
                mode: 0,
                sel: 0,
                d: (0, 1),
            },
            Undo,
            MoveSketchVertex {
                sk_sel: 0,
                v_sel: 2694987902808423761,
                mode: 2,
                target_sel: 0,
                dx: 0,
                dy: -5,
            },
            EditDetached {
                sk_sel: 0,
                mode: 1,
                sel: 1999436107075669070,
                d: (0, 0),
            },
            DrawDetached {
                obj_sel: 0,
                face_sel: 0,
                ground: false,
                circle: false,
                a: (0, 0),
                b: (1, 1),
                segments: 24,
            },
            DrawDetached {
                obj_sel: 0,
                face_sel: 0,
                ground: false,
                circle: false,
                a: (0, 0),
                b: (1, 1),
                segments: 24,
            },
            DrawDetached {
                obj_sel: 0,
                face_sel: 0,
                ground: false,
                circle: false,
                a: (6, 3),
                b: (1, 1),
                segments: 24,
            },
            EditDetached {
                sk_sel: 2552386907249400535,
                mode: 2,
                sel: 6003546425380297896,
                d: (1, -1),
            },
        ],
    )
    .expect("the second case holds");
    run_doc_case(
        vec![],
        vec![
            DrawDetached {
                obj_sel: 0,
                face_sel: 0,
                ground: false,
                circle: false,
                a: (2, 9),
                b: (1, 1),
                segments: 24,
            },
            Draft {
                obj_sel: 0,
                face_sel: 0,
                ground: false,
                shape: 0,
                a: (0, 0),
                b: (1, 1),
                sel: 0,
                segments: 24,
            },
            Undo,
            DrawDetached {
                obj_sel: 0,
                face_sel: 0,
                ground: false,
                circle: false,
                a: (0, 7),
                b: (3, 2),
                segments: 24,
            },
            RemoveSketchEdge {
                sk_sel: 514474551689365771,
                edge_sel: 793532006195983791,
            },
            EditDetached {
                sk_sel: 3152398421217032916,
                mode: 2,
                sel: 4484377984133330911,
                d: (-1, -1),
            },
        ],
    )
    .expect("the third case holds");
}

/// R34 (4) still sees a face edge the step made along a loose linked line
/// that stayed home: neither drawn by the gesture nor held before.
#[test]
fn a_copied_line_the_step_did_not_hold_before_still_fails() {
    let mut doc = Document::new();
    let ground = Plane::from_point_normal(Point3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 1.0))
        .expect("unit normal");
    let c = [
        Point3::new(0.0, 0.0, 0.0),
        Point3::new(1.0, 0.0, 0.0),
        Point3::new(1.0, 1.0, 0.0),
        Point3::new(0.0, 1.0, 0.0),
    ];
    let mut draw = |sides: &[usize]| {
        doc.draft_detached_new(ground, None, "Sides", |w| {
            for &k in sides {
                w.add_segment(c[k], c[(k + 1) % 4])?;
            }
            Ok(())
        })
        .expect("the sides lower")
        .0
        .sketches[0]
    };
    let line = draw(&[0]);
    let target = draw(&[2]);
    for k in [1, 3] {
        doc.sketch_mut(target)
            .expect("live")
            .add_segment(c[k], c[(k + 1) % 4])
            .expect("a side");
    }
    let before = detached_snapshot(&doc);
    // The missing side arrives as a copy: the line stays where it was.
    doc.sketch_mut(target)
        .expect("live")
        .add_segment(c[0], c[1])
        .expect("closes the square");
    assert!(doc.sketch(line).is_some_and(|sk| sk.edges().len() == 1));
    let op = DocOp::EditDetached {
        sk_sel: 0,
        mode: 0,
        sel: 0,
        d: (0, 0),
    };
    let gesture = Gesture {
        plane: ground,
        verts: c.to_vec(),
        segs: Vec::new(),
        made: Vec::new(),
    };
    let err = check_detached_untouched(&doc, 0, &op, &before, Some(target), Some(&gesture), false)
        .expect_err("the copy is seen");
    assert!(err.to_string().contains("copied, not taken"), "{err}");
}
