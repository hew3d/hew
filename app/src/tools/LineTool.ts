/**
 * LineTool — SketchUp-style chained-segment line drawing.
 *
 * Mode is decided by what's under the cursor — NOT by whether an editing
 * context is active. Eligibility of face mode follows the shared plain-object
 * policy in `faceDraw.ts` (or a richer predicate the Viewport injects via
 * `setFaceEligibility`):
 *   - Top level: any PLAIN object's face is eligible — ungrouped, not part
 *     of a component instance. Groups/Components keep their explicit
 *     double-click editing step.
 *   - Inside a context: only the entered object's faces are eligible.
 * This is what makes the #1 workflow — draw a line on a solid's face, at top
 * level, to split that face — work without first entering the object.
 *
 * Plane mode (sketches on any plane — no eligible face under the cursor;
 * design doc §1/§4): the drawing plane is resolved once, at the FIRST click
 * of a chain, and frozen for the rest of the gesture:
 *   - A top-level hover over a committed sketch whose plane is non-ground
 *     (`pick_sketch` + `planeFromSketch`) adopts THAT sketch's plane —
 *     SKETCH MODE — and every segment lands in that one sketch
 *     (`SketchTarget.existing`).
 *   - Otherwise the plane is the ground plane — PLANE MODE, today's
 *     behavior — and every segment is a draft on that plane
 *     (`SketchTarget.plane` → `draft_begin_plane`): the plane is the drafting
 *     context, so a segment lowers into whatever lies under it.
 *   On the ground plane with no active direction lock, every point is
 *   `[snap.x, snap.y, 0]` EXACTLY as before this generalization (no basis
 *   math) — bit-identical committed coordinates. WITH an active lock
 *   (`lockAxis`), the ground plane's cursor is the full 3D snap instead — a
 *   locked point (an up-arrow Z lock from a ground anchor, the canonical
 *   case) can genuinely leave z = 0, and `_commitPlaneSegment` re-homes the
 *   chain onto a real plane through the anchor when that happens (§2b),
 *   exactly as it already does for a lock leaving any other frozen plane —
 *   see `_planeCursor`'s doc. A snap straight above or below the anchor
 *   (the Blue axis) keeps its height the same way, lock or no lock, since
 *   flattened it would land on the anchor itself. On a non-ground plane, the cursor is the snap
 *   (already plane-constrained via `snapConstraint`) or, absent one,
 *   ray∩plane.
 *
 *   1. First click: anchor the first point.
 *   2. Each subsequent click commits ONE segment from the previous point to
 *      the new point via `draft_add_segment` in its own draft. The new point becomes the
 *      anchor for the next segment (chain forward).
 *   3. Rubber-band preview: a single line from the last placed point to the
 *      live cursor.
 *   4. Closing the loop: when a commit's regions_created() is non-empty, a
 *      face formed — call onCommit so the viewport refreshes, then end the
 *      chain (back to idle, ready to start a new line). A chain that
 *      re-homed (§2b) onto a different sketch and then visually returns to
 *      an earlier sketch's vertex does NOT close this way — welding and
 *      region detection are strictly per-sketch in the kernel — so that
 *      case is instead caught and surfaced honestly via a toast rather than
 *      silently accepted as an open (but visually closed-looking) chain.
 *   5. Finishing without closing: Enter on an empty buffer, a double-click,
 *      a click back on the last placed point (at any pace — see
 *      `_isReclick`), or Escape ends the chain but KEEPS the committed
 *      sketch geometry — just resets the tool to idle. A second Escape
 *      (already idle) is a full cancel().
 *
 * Face mode (an eligible Object face is under the cursor):
 *   1. Idle: snapConstraint picks the hovered eligible face and returns its
 *      plane, so the first point lands on the plane.
 *   2. Each click accumulates a point on that (now-locked) face plane.
 *   3. Rubber-band preview: a line from the last point to the cursor,
 *      projected onto the plane.
 *   4. Each click after the first commits ONE segment as its own draft on
 *      the face (`draft_begin_face`, one undo step), exactly like plane
 *      mode: the engine lowers it into face topology where it separates
 *      regions, the object's owned sketch where it is a loose line, or a
 *      free sketch over no face. No chain has to reach a face edge. A click
 *      back on the chain's start ends it; a click back on its last point,
 *      Enter, double-click, or Escape end it too (nothing is pending).
 *      `onFaceImprint(object)` / `onCommit` refresh the viewport per what
 *      the draft's report says changed. A typed kernel error is surfaced via
 *      the toast callback; no geometry fix-up is attempted.
 *
 * VCB length entry (both modes): capturingInput() is true once at least one
 * point is placed. Typing digits/./- (and imperial tokens) feeds
 * editLengthBuffer; Enter commits a segment of the exact typed length along
 * normalize(cursor - prev) (falling back to the last rubber-band direction;
 * ignored if no direction is available yet).
 */

import { t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { Tool, Snap, SnapConstraint, EditContext, OnMeasurement, BlockedEntry } from './types'
import { editContextEq } from './types'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import type { V3 } from '../viewport/geoHelpers'
import { rayPlaneIntersect, facePlaneBasis } from '../viewport/geoHelpers'
import { parseKernelErrorCode, kernelErrorMessage } from '../kernelErrors'
import { makeFatSegments, disposeFatSegments, PREVIEW_LINE_STYLE, type FatSegmentsOpts } from '../viewport/fatLine'
import { axisColorForDirection, axisColorsForTheme } from '../viewport/axisColors'
import { getResolvedTheme } from '../settings/theme'
import { formatLength, parseTypedLength, getLengthUnit } from '../settings/units'
import { arrowToAxis, editLengthBuffer, isLengthInputKey, pointAlong, lockedTypedDirection, nextIdlePlaneLock, axisLockColorName } from './moveInput'
import { isEntryKey, noteTypedAttempt, openEntryClass, typedEntryBlocked, typeInto, type EntryClass, typedLengthReadout } from './typedEntry'
import { RetypeWindow, idleRetypeCapturesKey } from './retypeWindow'
import { displayedLength, isFreePick } from './displayedValue'
import { segmentLength, directionBetween, rehomePlaneNormal, dotV3 } from './lineInput'
import { FROM_POINT_SNAP_PX, ReferenceLines, drawingFrame, resolveDrawCursor, resolveIdleReference, faceEdgeSnap, edgeUsableOn, type DrawCursor } from './referenceLines'
import { SNAP_BREAK_RADIUS_PX } from '../viewport/snapService'
import type { SketchTarget } from './sketchGesture'
import { DetachedMode, type OnDetachedChange } from './detachedMode'
import { runDraft, addDraftSegment, refreshAfterDraft, refreshAfterUndone, draftClosedLoop, draftTargetFromSketchTarget, faceDrawsDetached, type DraftTarget } from './draftCommit'
import { cameraView } from './viewPlaneInference'
import { namedPointLeavesPlane, isNamedPointSnap, pointOnPlane, drawPlaneThrough, isGroundPlane, isPointOnDrawPlane, planeKey, SketchPickCache, resolveIdleDrawTarget, resolveClickDrawTarget, DrawPlaneTracker, pinnedPlaneThrough, faceStageDrawPlane, idleFallbackPlane, customPipPlaneFor, pinCustomPlane, type DrawPlane, type IdleDrawTarget, type CameraView, type DrawPlaneState, type IdleHoverResolution } from './drawPlane'
import { getDrawingAxes } from './drawingAxes'
import { LockEndOnCue } from '../viewport/lockEndOn'
import { cueColors } from './FollowMeTool'
import { ineligibleFacePlane, FacePickCache, defaultFaceEligible, worldFaceNormal, worldFacePlane, snapOnObjectBoundary, type FaceEligible, type FaceThroughPick, cursorOnFrozenPlane, firstPointOnFace, FACE_PLANE_EPS_M } from './faceDraw'
import { pickRenderMode } from './pickPolicy'
import { PlanePin } from './planePin'
import { heldFaceStands, heldPlaneStands, onlyFaceGone, withoutStaleSketch } from './gestureAnchor'
import { isCoarsePointer } from '../platform'
import type { ReferenceEdge, ReferenceEdgeGesture } from './referenceEdge'
import { ShiftHold, offAxis } from './shiftHold'

export type OnLineCommit = (sketchHandle: bigint) => void
export type OnFaceImprint = (objectId: bigint) => void
export type OnToast = (message: string, code?: string) => void

/** Tolerance for colouring the rubber band by axis (tool-parity playtest2
 *  §2c) — a label/colour decision, not a snap decision (the kernel already
 *  decided whether/what to snap; this only decides how to PAINT the result).
 *  Matches `inferenceColor.ts`'s `AXIS_LABEL_TOL_DOT` (10°) so the preview
 *  line and the inference tooltip chip never disagree about which axis a
 *  direction reads as. */
const LINE_AXIS_PREVIEW_TOL_DOT = Math.cos((10 * Math.PI) / 180)

/** Preview line width while an EXPLICIT direction lock (`lockAxis`) holds —
 *  wider than the default `PREVIEW_LINE_STYLE.widthPx`, so a hard lock reads
 *  heavier on screen than the kernel's own soft-axis inference (tool-parity
 *  playtest2 §2c: "soft vs hard must be distinguishable" — SketchUp uses a
 *  bolder line for an explicit hold; this mirrors that). Soft inference
 *  keeps the default width and gets only the colour change, so the two are
 *  distinguishable at a glance without either one looking alarming. */
const HARD_LOCK_PREVIEW_WIDTH_PX = 4.0

/** Point-coincidence tolerance for the cross-sketch "spans two planes"
 *  honest-refusal check (`_commitPlaneSegment`, playtest-2 review finding
 *  B) — mirrors the kernel's own `tol::POINT_MERGE` (`find_or_plan_vertex`,
 *  kernel/src/sketch.rs), the exact distance within which the kernel would
 *  treat two points in the SAME sketch as one vertex. Using anything looser
 *  would flag ordinary near-misses that the kernel wouldn't consider
 *  coincident anyway; anything tighter could miss the exact case this
 *  exists to catch. */
const CHAIN_VERTEX_MERGE_EPS = 1e-9

/** Degenerate-segment threshold for the commit gates (`_commitPlaneSegment`,
 *  `_appendFacePoint`) — mirrors `kernel::tol::POINT_MERGE`, the EXACT
 *  threshold of the kernel's own refusal (`SketchError::DegenerateSegment`:
 *  endpoints within `POINT_MERGE` of each other after vertex merging,
 *  kernel/src/sketch.rs). These gates exist to PREDICT that refusal with a
 *  friendly toast instead of committing speculatively, so they must sit
 *  exactly on the kernel's line. Sitting looser (the legacy hardcoded 1e-8)
 *  refused segments the kernel itself accepts — and reopened the locked-click
 *  degeneracy as a nanometre band: the inference engine's lock-projection
 *  disqualification reads `tol::POINT_MERGE` directly, so a candidate whose
 *  projection landed in [POINT_MERGE, 1e-8) was returned as a real winner and
 *  then refused here. One threshold, defined by the kernel, read by all three
 *  layers, keeps them agreeing by construction.
 *
 *  Compared INCLUSIVELY (`<=`), because the kernel's own test is inclusive:
 *  `Point3::approx_eq` is `length_squared() <= tolerance * tolerance`. A strict
 *  `<` here would let a segment of length exactly `POINT_MERGE` past this gate
 *  and straight into the kernel's refusal, reporting the wrong message for a
 *  one-value band — agreeing on the magnitude but not on the boundary is not
 *  agreeing. */
const DEGENERATE_SEGMENT_EPS = 1e-9

/** Toast for a typed length with no direction to apply it in: the cursor
 *  is still on the chain's last point (`_commitTyped`). */
const noDirectionMessage = (): string => t`Move the cursor to point the line, then type the length.`

/** Toast for a click that resolved onto the chain's last point while the
 *  cursor was somewhere else (a snap that collapsed back onto it). A click
 *  ON the last point finishes the chain instead (`_isReclick`). On a touch
 *  screen (`isCoarsePointer`) there is no cursor to move and no Enter key,
 *  so it speaks of taps, and of tapping the point again, which finishes. */
export function samePointMessage(): string {
  return isCoarsePointer()
    ? t`That tap landed on the last point. Tap somewhere else to continue, or tap it again to finish.`
    : t`That click landed on the last point. Move the cursor off it and click again, or press Enter to finish.`
}

/** Toast for a typed length of zero (`_commitTyped`, `_retypeLast`). */
const zeroLengthMessage = (): string => t`A line needs a length. Type a length other than 0.`

/** How far past the anchor, along a fresh axis lock, `_readoptFaceForLock`
 *  probes for the face the lock actually runs along. A millimetre: past any
 *  merge tolerance at the shared edge, well inside any face a drawing
 *  gesture could be aimed at. */
const READOPT_PROBE_M = 1e-3

/** |cos| below which a unit lock direction counts as lying IN a face plane
 *  (`_readoptFaceForLock`) — a numerical guard, not a kernel tolerance. */
const LOCK_IN_PLANE_EPS = 1e-6

/** Metres off a face's plane a point may sit and still count as ON that
 *  face for the face re-adoption tests (`_faceCursor`, `_readoptFaceForPoint`,
 *  `_readoptFaceForLock`) — the kernel's own plane tolerance scale
 *  (`GROUND_PLANE_EPS`), well below any drawn feature. */
const ANCHOR_ON_PLANE_EPS_M = 1e-6

/** Plane chain: idle, or anchored on a frozen `DrawPlane`/`SketchTarget`
 *  with the last placed point (world-space; z = 0 exactly on the ground
 *  plane — see the module doc). */
type PlaneStage =
  | { kind: 'idle' }
  | { kind: 'anchored'; plane: DrawPlane; target: SketchTarget; anchor: V3 }

/** Face chain: idle, or anchored on a specific face plane with accumulated points. */
type FaceStage =
  | { kind: 'idle' }
  | {
      kind: 'anchored'
      object: bigint
      face: bigint
      normal: V3
      /** A world-space point that lies on the face plane (the first click). */
      planePoint: V3
      /** All points placed so far on the plane, in order. */
      points: V3[]
    }


/**
 * The segment just placed, kept in a `RetypeWindow` (retypeWindow.ts) so a
 * length typed straight after the click resizes THAT segment — SketchUp's
 * "click the end point, then type the length" — rather than starting the
 * next one. Unlike the closed shapes, a Line chain stays live after the
 * click, so the same typed length has two possible meanings; the pointer
 * decides: the window stays open only while the pointer has not moved
 * since the commit (`RETYPE_POINTER_STILL_COS`), and the moment it moves,
 * a typed length is the NEXT segment along the cursor, exactly as before.
 *
 * Both modes retract and re-lay the committed segment through the shared
 * undo/re-commit cycle (every click is its own draft = one undo step),
 * restoring the chain bookkeeping (`_chainVertices`, `_prevSegmentDir`, the
 * anchor / the face chain's points) to what it was before that segment so
 * the re-commit is indistinguishable from the original click.
 */
type RetypeSpec = ChainLatch & (
  | {
      mode: 'plane'
      plane: DrawPlane
      target: SketchTarget
      anchor: V3
      endpoint: V3
      chainLen: number
      prevSegmentDir: V3 | null
    }
  | {
      mode: 'face'
      object: bigint
      face: bigint
      /** The point the hot segment starts from, its far end, and the index of
       *  that far end in the chain (the chain's length before the segment). */
      anchor: V3
      endpoint: V3
      index: number
    }
)

/**
 * A Line chain's Detached latch (separate-shapes design §6.1, D12), as it
 * stood BEFORE the retypeable segment: a retype retracts that segment and
 * re-lays it, so the chain's latch and the detached sketch it continues
 * must be put back first — the first segment of a detached chain CREATES the
 * sketch, and its undo deletes it. `segDetached` is the mode the segment
 * itself was drawn with.
 */
type ChainLatch = {
  chainDetachedBefore: boolean | null
  chainSketchBefore: bigint | null
  segDetached: boolean
  /** The segment recorded no history step and is held for the chain's twin
   *  (duplicate-draw-twin D6): a retype drops it and recommits. */
  held?: boolean
  /** The chain's held segments and recorded mark before the segment
   *  (D6): a retype that retracts the segment puts them back, so a retyped
   *  segment that was the chain's only recorded one can still end in a
   *  twin, and held segments it cleared come back. */
  heldBefore: HeldSegment[]
  recordedBefore: boolean
}

/** A segment of a Line chain whose draft recorded nothing: the two points,
 *  kept until the chain ends (duplicate-draw-twin D6). */
type HeldSegment = { a: V3; b: V3 }

/** Why a lock that leaves the face blocks the click: the kernel's own copy
 *  for a point off the drawing surface, shown before anything is tried. */
function offFaceReason(): string {
  return kernelErrorMessage('PointOffPlane', '')
}

/** How far, in canvas pixels, the pointer may drift after the commit and
 *  still count as "not moved" for the retype window — comfortably above a
 *  resting hand's jitter, well below any deliberate move to aim the next
 *  segment. Read off `onPointerScreenMove` (Tool interface), which works
 *  under parallel projection too. */
const RETYPE_POINTER_STILL_PX = 4
/** cos(0.005 rad): the ray-angle fallback for the same test when no screen
 *  coordinate has been seen (a host that never calls `onPointerScreenMove`)
 *  — perspective only; under parallel projection every ray shares one
 *  direction, which is exactly why the pixel test above is the primary. */
const RETYPE_POINTER_STILL_COS = Math.cos(0.005)

export class LineTool implements Tool {
  /** Idle over empty space, the plane follows the view (`Tool.followsViewPlane`). */
  readonly followsViewPlane = true
  readonly name = 'Line'
  /** Click-drag-release works as well as click-click (Tool.dragCommits). */
  readonly dragCommits = true

  /** Live camera feed (Tool.updateCamera): keeps the view direction the idle
   *  picker infers the drawing plane from. */
  updateCamera(camera: THREE.Camera): void {
    this._view = cameraView(camera)
  }

  /** The pointer left the canvas (Tool.onPointerLeave): nothing is hovered,
   *  so the idle hover's plane patch, its "Facing" hint line and its projected verdict go with it. A
   *  lock, a pin and an anchored gesture are choices, not hover, and stay;
   *  the next move (or a held-pointer replay) rebuilds the hover. */
  onPointerLeave(): void {
    this._planeTracker.leave()
    this._idleInferred = null
    this._idleProjected = false
  }

  /** Live status-bar guidance for the current stage (see Tool.statusHint). */
  statusHint(): string {
    const blocked = this.blockedReason()
    if (blocked !== null) return blocked
    const anchored = this.planeStage.kind !== 'idle' || this.faceStage.kind !== 'idle'
    const base = this._stageHint()
    if (!anchored) return this.sep.hint(base, true)
    // D12: the mode is latched when a chain's first segment commits; a tap
    // after that applies to the next chain.
    if (this.chainDetached !== null && !this.chainForced && this.chainDetached !== this.sep.on) {
      return this.sep.on
        ? this.sep.hint(base, false, true)
        : `${base} ${t`This line stays detached; the next one will not.`}`
    }
    return this.sep.hint(base, false)
  }

  private _stageHint(): string {
    if (this._dragDone && this.retype.isOpen) {
      return t`Type a length to resize the line you just drew, or click to start a new one.`
    }
    if (this.planeStage.kind !== 'idle' || this.faceStage.kind !== 'idle') {
      if (this.retype.isOpen) {
        return t`Type a length to resize the segment you just drew, or move to start the next one — double-click or Esc to finish.`
      }
      return t`Click the next point — type a length for an exact segment; double-click or Esc to finish.`
    }
    if (this.idlePlaneLock !== null) {
      const axis = axisLockColorName(this.idlePlaneLock)
      return t`Locked to the ${axis} plane — click to start; same arrow or Esc unlocks.`
    }
    if (this.pin.current !== null) {
      return t`Pinned to the hovered plane — click to start; Shift again or Esc unpins.`
    }
    if (this._idleInferred !== null && this._idleInferred.axis !== 2) {
      const axis = axisLockColorName(this._idleInferred.axis)
      return t`Facing the ${axis} plane — click to start a line on it; ↑ for the ground, Shift pins it.`
    }
    return t`Click to start a line — on the ground plane or any face or sketch.`
  }

  private planeStage: PlaneStage = { kind: 'idle' }
  private faceStage: FaceStage = { kind: 'idle' }
  private preview: THREE.Group
  private wasmScene: WasmScene
  private onCommit: OnLineCommit
  private onFaceImprint: OnFaceImprint
  private onToast: OnToast
  private onMeasurementCb: OnMeasurement
  /** Detached mode (Ctrl/Cmd tap): the next chain joins nothing. */
  private readonly sep: DetachedMode
  /** The mode the CURRENT chain latched at its first committed segment
   *  (D12), or null before one commits. Every segment of the chain uses it,
   *  whatever a later tap does to `sep`. */
  private chainDetached: boolean | null = null
  /** The chain's latch was forced Detached (a locked face), not chosen: the
   *  toggle says nothing about it, so the hint shows no mismatch. */
  private chainForced = false
  /** The detached sketch the chain's first segment created (the draft
   *  report's `sketches[0]`); later segments continue into it. Null before
   *  the first segment, off a detached chain, and after a re-home onto a new
   *  plane (which starts a new detached sketch there). */
  private chainSketch: bigint | null = null
  /** The chain's segments whose drafts recorded no history step, in order
   *  (duplicate-draw-twin D6). Committed as ONE flagged draft when the chain
   *  ends with every segment held; dropped when any segment recorded. */
  private _held: HeldSegment[] = []
  /** Some segment of the chain recorded a step: its held segments are dropped. */
  private _chainRecorded = false
  /** Busy left the chain alive: it never twins, and a retype keeps it so. */
  private _busyTainted = false
  /** The last committed segment was held (read by a retype's `next`). */
  private _lastSegHeld = false

  /** The current editing context (component-edit-parity.md phase A1) — a
   *  single value replacing the old `_activeContext`/`_activeComponent`
   *  duck-typed fields. `_activeContext`/`_activeInstance` below are
   *  read-only views derived from it, kept so the rest of this file's
   *  object-context logic (which predates this refactor) is untouched. */
  private _editContext: EditContext = { kind: 'top' }

  /** The entered OBJECT id, or null — unchanged meaning/behavior from the
   *  old `_activeContext` field. */
  private get _activeContext(): bigint | null {
    return this._editContext.kind === 'object' ? this._editContext.id : null
  }

  /** The entered component INSTANCE id, or null (component-edit-parity.md
   *  phase A2) — the new case this refactor adds. Plane-mode drawing routes
   *  through `begin_sketch_on_plane_in_instance`/def-owned sketches, and
   *  face-mode commits open their draft with `draft_begin_face_in_instance`,
   *  whenever this is set. */
  private get _activeInstance(): bigint | null {
    return this._editContext.kind === 'instance' ? this._editContext.id : null
  }

  /** VCB buffer — raw string being typed by the user (length, in display units) */
  private typed: string = ''

  /** The text of the ended window's buffer, as last shown (the buffer itself
   *  lives in `retype`). Non-empty only in the ended state (D39). */
  private _endedText = ''
  /** The caller's readout, undecorated: the ended box carries a `blocked`
   *  reason, which `DetachedMode.report` does not pass on. */
  private readonly onMeasurementRaw: OnMeasurement

  /** The segment (or face-path point) just placed, resizable by a typed
   *  length until the pointer moves — see `RetypeSpec`. */
  private readonly retype: RetypeWindow<RetypeSpec>
  /** The pointer ray direction when the window was armed; a move past
   *  `RETYPE_POINTER_STILL_COS` from it closes the window (the fallback
   *  test — see `_retypeScreen`). */
  private _retypeRayDir: V3 | null = null
  /** The pointer's canvas-pixel position when the window was armed, and
   *  the latest one seen — a drift past `RETYPE_POINTER_STILL_PX` closes
   *  the window (the primary "has the pointer moved?" test). */
  private _retypeScreen: [number, number] | null = null
  private _lastScreen: [number, number] | null = null
  /** The most recent pointer ray direction (move or press) — what a commit
   *  arms the window with. */
  private _lastRayDir: V3 | null = null
  /** The ray of the last press or move, so a hover replayed at a parked
   *  pointer (the same ray, rebuilt) is not taken for the pointer moving
   *  on (`onPointerMove`'s `_closedByClick`). */
  private _lastPointerRay: Ray | null = null
  /** True while a retype is re-laying a segment, so the commit path does
   *  not re-arm the window from inside the cycle (the window re-arms
   *  itself on the outcome). */
  private _retyping = false

  /** Last rubber-band cursor positions, tracked for typed-entry direction */
  private _lastPlaneCursor: V3 | null = null
  private _lastFaceCursor: V3 | null = null
  /** The snap `_faceCursor` put in place of the engine's for the last cursor
   *  (a line along or square to the reference edge), or null. */
  private _faceReferenceSnap: Snap | null = null


  /** Current axis lock: 0=X, 1=Y, 2=Z, null=free. Mirrors MoveTool. */
  private lockAxis: 0 | 1 | 2 | null = null
  /** A direction held by Shift that is no drawing axis (`shiftHold.ts`); the
   *  snap engine holds the cursor to its line. Never set with `lockAxis`. */
  private lockDir: V3 | null = null
  /** The snap kind that showed `lockDir`, for the chip. */
  private lockDirKind = ''
  /** The direction the cursor shows, for a Shift press. */
  private readonly shiftHold = new ShiftHold()
  /** True when the *current* axis lock was set by holding Shift (vs. an arrow). */
  private shiftAxisLock: boolean = false

  /** The direction (world-space, normalized) of the LAST committed segment
   *  of the current plane-mode chain, or null before any segment has been
   *  committed (the chain's first segment, or no chain in progress). Feeds
   *  `rehomePlaneNormal` (tool-parity playtest2 §2b) when a locked segment
   *  leaves the frozen plane — the new plane spans this direction and the
   *  new segment's, keeping an L-shaped chain coplanar. Reset to null
   *  whenever a chain starts fresh (`_onPointerDownPlane`'s idle branch)
   *  or ends (`_endChain`/`cancel`). */
  private _prevSegmentDir: V3 | null = null

  /** Every vertex committed so far in the current plane-mode chain, each
   *  tagged with the kernel sketch handle it actually landed in — spans
   *  re-homes (tool-parity playtest2 §2b), so a chain that re-homes across
   *  several planes/sketches still has its FULL history here, not just the
   *  current leg's. Feeds the honest-refusal check in `_commitPlaneSegment`
   *  (playtest-2 review finding B): welding (`find_or_plan_vertex`,
   *  kernel/src/sketch.rs) and region detection are strictly PER-SKETCH (no
   *  cross-sketch vertex graph — ARCHITECTURE.md's "no implicit welding"
   *  applies here too), so a chain that re-homes and then visually returns
   *  to a point from an EARLIER sketch creates a merely-coincident new
   *  vertex there — not a weld, not a closed region — with nothing to tell
   *  the kernel otherwise. Reset to `[]` at every point `_prevSegmentDir`
   *  is (a fresh chain start or a chain end), for the same reason: both
   *  describe "no committed history for the chain in progress". */
  private _chainVertices: { point: V3; plane: string }[] = []

  /** The snap last seen on hover — `Viewport.publishSnapCues`'s established
   *  `'lastSnap' in activeTool` opt-in (`DimensionTool`'s own field, same
   *  contract). Mirrors the raw `snap` argument to `onPointerMove` exactly,
   *  EXCEPT while a reference-line inference (`referenceLines.ts`) is winning: then this reports that
   *  candidate as a synthetic `Snap` (`kind: 'from-point'`), so the cursor-
   *  anchored tooltip chip and the CueLayer dashed guide line both track
   *  the point a click would actually commit, not wherever SnapService
   *  first resolved. Cleared to `null` whenever plane mode has no cursor to
   *  report (idle, or a degenerate ray) — face mode never sets this. */
  lastSnap: Snap | null = null

  /** The camera's eye, fed by `updateDiskScale` each frame (null until the
   *  first one — every unit test that never wires a camera in). */
  private _cameraPos: V3 | null = null

  /** Live pixel-scale feed: the reference-line acquire radius is a SCREEN
   *  distance (`ReferenceLines.tolerance`). */
  updateDiskScale(camera: THREE.Camera, worldPerPixel: (dist: number) => number): void {
    this._cameraPos = [camera.position.x, camera.position.y, camera.position.z]
    this.refs.updateScale(camera, worldPerPixel)
    this.endOn.updateScale(camera, worldPerPixel)
  }

  /** The end-on lock's blocked state (`viewport/lockEndOn.ts`): an arrow
   *  lock running straight at the viewer leaves the cursor on the anchor
   *  with nothing hovered, so a click would place nothing. Shown before the
   *  click; the click does nothing; a typed length still commits. */
  private readonly endOn = new LockEndOnCue()

  /** Re-judge the end-on state for a pointer event: blocked only while a
   *  lock holds the resolved `cursor` on the segment's start `from`. */
  private _judgeEndOn(snap: Snap | null, ray: Ray, from: V3, cursor: V3): boolean {
    const held = this._locked() && segmentLength(cursor, from) <= DEGENERATE_SEGMENT_EPS
    return this.endOn.judge(held, snap, from, ray)
  }

  /** The end-on lock's reason while its blocked state is on, else null. */
  blockedReason(): string | null {
    if (!this._locked() || !this.capturingInput()) return null
    if (this._lastFaceCursor !== null && this._leavesFace(this._lastFaceCursor)) return offFaceReason()
    return this.endOn.reason()
  }

  /** Whether a segment to `point` is one the face chain cannot draw: a lock
   *  holds it off the face, and the chain cannot leave (it has a segment on
   *  the face already, or drawing is inside an entered Object). A bare anchor
   *  at the top level leaves the face instead (`_leaveFaceForPlane`). */
  private _leavesFace(point: V3): boolean {
    if (this.faceStage.kind !== 'anchored' || !this._locked()) return false
    if (this.faceStage.points.length === 1 && this._activeContext === null) return false
    return !this._onFacePlane(point)
  }

  /** The measurement box in the blocked state: what it would read, with the
   *  reason. */
  private _showOffFace(text: string): void {
    const blocked: BlockedEntry = { code: 'PointOffPlane', reason: offFaceReason() }
    this.onMeasurementRaw(this.sep.decorate(text), { blocked })
  }

  /** Beside the cursor: the end-on lock's reason while it blocks the click. */
  hoverHint(): string | null {
    return this.blockedReason()
  }

  /** Reference points and lines (design §3, `referenceLines.ts`): the
   *  from-point closing inference this tool used to hold privately, now
   *  shared by the five draw tools, plus the dwell ring and the start
   *  shape's corners. */
  private readonly refs = new ReferenceLines()

  /**
   * `_planeCursor`'s result, then the reference-line inference layered on
   * top when it wins precedence over the resolved `snap`
   * (`FROM_POINT_WEAK_SNAP_KINDS`) — shared by the move-preview and the
   * click-commit path so a click always lands exactly where the preview/
   * chip showed it would. The gesture's own points are the chain's EARLIER
   * vertices (every one except the current segment's start); an off-plane
   * one offers its foot. A snap `_planeCursor` dropped onto the plane keeps
   * its kind and gains the tie line's source (`projectedSnap`). Returns null
   * only when `_planeCursor` itself does (no cursor at all).
   */
  private _resolvePlaneCursor(
    snap: Snap | null, ray: Ray, plane: DrawPlane,
  ): { point: V3; snap: Snap | null } | null {
    const cursor = this._planeCursor(snap, ray, plane)
    if (cursor === null) return null
    if (this.planeStage.kind !== 'anchored') return { point: cursor, snap }
    const anchor = this.planeStage.anchor
    const lockDir = this._locked() ? directionBetween(anchor, cursor) : null
    // A hard axis lock with the cursor still on the anchor has no direction
    // to intersect with: no reference line applies yet.
    if (this._locked() && lockDir === null) return { point: cursor, snap }
    const out = resolveDrawCursor(this.refs, {
      snap, cursor, plane, anchor, lockDir,
      frame: () => drawingFrame(this.wasmScene),
      gesture: this._chainVertices.slice(0, -1).map((v) => v.point),
      projected: this._snapProjected,
    })
    if (out.reference) this._snapProjected = false
    return { point: out.point, snap: out.snap }
  }

  /** The last pointer ray's direction seen by either `onPointerMove` or
   *  `onPointerDown` — a best-effort "current view direction" for
   *  `rehomePlaneNormal`'s view-facing fallback (tool-parity playtest2
   *  §2b), since a typed (VCB) commit has no ray of its own at commit time.
   *  Never reset — a stale value from a moment ago is still a reasonable
   *  camera-direction proxy, and there is always a fresh one by the time a
   *  gesture reaches its second point (the pointer had to move there). */
  private _lastViewDir: V3 | null = null

  /** Idle plane lock (design §5.2): while FULLY idle (no anchored stage),
   *  an arrow key locks the future plane's NORMAL to a world axis (0=X/red,
   *  1=Y/green, 2=Z/blue — `arrowToAxis`); the same arrow again, or
   *  Escape/ArrowDown, clears it. An ACTIVE lock overrides face pick and
   *  sketch-hover adoption on the next click (SketchUp: an explicit lock
   *  beats inference) — see `_currentMode`/`_resolveClickTarget`. Survives a
   *  completed gesture (cleared only by `cancel()`, which
   *  `onDocumentReset()`/`setEditContext()` already route through). */
  private idlePlaneLock: 0 | 1 | 2 | null = null

  /** The last hover point seen while idle-locked (design §6 bullet 1) — feeds
   *  `drawPlaneState()`'s locked plane. Reset to null whenever the
   *  lock itself changes (a fresh lock has no hover yet) and by `cancel()`. */
  private _lastIdleHoverPoint: V3 | null = null

  /** The camera's forward direction and eye, refreshed every frame via
   *  `updateCamera` (view-plane inference: the idle picker infers the axis
   *  plane that faces the camera from it). `null` until the first frame, so a
   *  caller that never feeds a camera keeps the ground fallback. */
  private _view: CameraView | null = null
  /** What the idle picker inferred from the view at the last hover (step 7:
   *  the axis plane facing the camera) with the ray it was resolved for, or
   *  null when the ground, a face, a sketch, a lock or a pin decided
   *  instead. Drives, for a vertical plane, the inference line of the
   *  status hint (the cursor cue reads `drawPlaneState()`). */
  private _idleInferred: { axis: 0 | 1 | 2; plane: DrawPlane; ray: Ray } | null = null
  /** What `drawPlaneState()` reads: the cursor ray, and the plane the last
   *  idle hover resolved when no lock or pin decided it (view-die design
   *  §3.4). */
  private readonly _planeTracker = new DrawPlaneTracker()

  /** Shift-pinned drawing plane (GitHub issue 14) — see planePin.ts and
   *  RectangleTool's identical field. Idle-only; a pin displaces an arrow
   *  lock and vice versa. */
  private readonly pin = new PlanePin()

  /** Per-pointer-event `pick_face` memo — see `FacePickCache` in faceDraw.ts. */
  private readonly _pickCache = new FacePickCache()
  /** Per-pointer-event `pick_sketch` memo — see `SketchPickCache` in drawPlane.ts. */
  private readonly _sketchPickCache = new SketchPickCache()

  /** Run `pick_face` for `ray` and return the eligible {object, face} pair
   *  (or null), reusing a cached result for the same `ray` reference if one
   *  was already computed earlier in this same pointer event. */
  private _eligiblePickFor(ray: Ray): { object: bigint; face: bigint } | null {
    return this._pickCache.pickFor(this.wasmScene, ray, (object, instance) =>
      this._isEligible(object, instance))
  }

  /**
   * The eligible face a click at `snap` means, with its world plane. For a
   * snap ON an object's edge or corner (`snapOnObjectBoundary`) the plain
   * pick under the ray is a coin toss between the faces meeting there — or
   * a miss, which sent the chain to the GROUND plane, so a line clicked
   * from a cube's bottom corner to its top far corner committed as a ground
   * sketch to the bottom far corner instead — so the ranked boundary pick
   * (`FacePickCache.faceThrough`) answers: the most camera-facing eligible
   * face whose plane holds the snapped point (and every point in `also` —
   * the chain's anchor, when the second point is deciding which of an
   * edge's faces the first click meant). Any other snap keeps the plain
   * pick, with the plane read from it.
   */
  private _facePickAt(snap: Snap | null, ray: Ray, also: readonly V3[] = []): FaceThroughPick | null {
    if (snapOnObjectBoundary(snap)) {
      return this._pickCache.faceThrough(
        this.wasmScene, ray, (object, instance) => this._isEligible(object, instance),
        this._activeInstance, [[snap.x, snap.y, snap.z], ...also],
      )
    }
    const eligible = this._eligiblePickFor(ray)
    if (eligible === null) return null
    // The plain pick's plane: its world normal, through the snapped point
    // (which the idle `snapConstraint` already holds to this face's plane)
    // — no second kernel query for the plane's own point.
    const normal = worldFaceNormal(this.wasmScene, eligible.object, eligible.face, this._activeInstance)
    if (normal === null) return null
    return { ...eligible, normal, point: snap !== null ? [snap.x, snap.y, snap.z] : [0, 0, 0] }
  }

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    onCommit: OnLineCommit,
    onToast: OnToast,
    onFaceImprint: OnFaceImprint,
    onMeasurement: OnMeasurement = () => { /* no-op */ },
    onDetachedChange: OnDetachedChange = () => { /* no-op */ },
  ) {
    this.wasmScene = wasmScene
    this.preview = previewGroup
    this.onCommit = onCommit
    this.onFaceImprint = onFaceImprint
    this.onToast = onToast
    this.sep = new DetachedMode(onMeasurement, onDetachedChange)
    this.onMeasurementCb = this.sep.report
    this.onMeasurementRaw = onMeasurement
    this.retype = new RetypeWindow(wasmScene, { buffer: isLengthInputKey }, true, (touched) => {
      refreshAfterUndone(touched, {
        onObject: (o) => this.onFaceImprint(o),
        onSketch: (sketch) => this.onCommit(sketch),
      })
    })
  }

  /** The single editing-context channel (component-edit-parity.md phase A1;
   *  replaces `setActiveContext`). Re-asserting the SAME context must not
   *  abort an in-progress gesture — mirrors the old field's guard. */
  setEditContext(ctx: EditContext): void {
    if (editContextEq(ctx, this._editContext)) return
    this._editContext = ctx
    this._dropHeld() // the held segments belong to the old context
    this.cancel()
  }

  /**
   * Provide snap constraints: a constraint plane while drawing on a face or
   * a non-ground plane/sketch (so off-plane/occluded geometry is excluded),
   * and/or an axis lock (arrow keys / Shift, mirroring MoveTool) once a
   * chain is anchored.
   *
   * - Anchored (plane or face): always include `anchor` (the last placed
   *   point) — the inference engine derives anchor-dependent candidates
   *   from it (a Tangent snap is "the rim point where the segment from the
   *   anchor touches the circle", the true-curves design). With an
   *   axis locked, additionally include `lockAxis` so the snap collapses
   *   onto the locked line.
   * - Face-anchored: ALSO return the known face plane's `constraintPlane`
   *   (unconditionally — independent of any axis lock) so subsequent snaps
   *   stay on that plane.
   * - Plane-anchored on a NON-ground plane (sketch mode): same —
   *   `constraintPlane` from the frozen plane. Ground-anchored keeps
   *   today's unconstrained behavior (just the axis lock, if any).
   * - Idle: pick the hovered face (any eligible Object, scoped by
   *   `_activeContext` exactly like PushPullTool) and return its plane so
   *   the FIRST-click point lands precisely on the face; absent that, a
   *   top-level hover over a non-ground sketch returns ITS plane so the
   *   first click lands on it. Inside an entered object only that object's
   *   faces constrain: nothing else there takes a click.
   * - Idle over nothing with the view facing a vertical (or moved-frame)
   *   axis plane (picker step 7): `fallbackPlane` only — a miss lands on
   *   that plane, but the kernel is not constrained, so geometry anywhere
   *   still snaps.
   * - No eligible face/sketch under the cursor and nothing anchored: return
   *   null (ground, unconstrained).
   */
  snapConstraint(ray: Ray): SnapConstraint | null {
    const lockPart: { anchor?: [number, number, number]; lockAxis?: 0 | 1 | 2; lockDirection?: [number, number, number] } = {}
    // After a dragged line (`_dragDone`) the chain held for its retype
    // window is no gesture: the next press is a FIRST click and must resolve
    // exactly as an idle one would — no anchor, no frozen plane.
    const live = !this._dragDone
    const anchorPoint = live ? this._currentAnchor() : null
    if (anchorPoint !== null) {
      lockPart.anchor = anchorPoint
      if (this.lockAxis !== null) {
        lockPart.lockAxis = this.lockAxis
      }
      if (this.lockDir !== null) lockPart.lockDirection = this.lockDir
    }

    if (live && this.faceStage.kind === 'anchored') {
      // The FIRST segment of a face chain is not held to the adopted face:
      // the anchor sits on an edge two faces share as often as not, and
      // which of them the user means is only known from where the second
      // point goes (`_faceCursor` re-adopts the face that holds both).
      // A lock decides that instead (`_readoptFaceForLock`), and from the
      // second segment on the chain stays on its face.
      if (this.faceStage.points.length === 1 && !this._locked()) {
        return Object.keys(lockPart).length > 0 ? lockPart : null
      }
      return {
        ...lockPart,
        constraintPlane: {
          point: this.faceStage.planePoint,
          normal: this.faceStage.normal,
        },
        // Dropped onto the face and disclosed (`_faceCursor`), so X-ray and
        // Wireframe may offer hidden points through it.
        seeThroughPoints: true,
      }
    }

    if (live && this.planeStage.kind === 'anchored') {
      if (this.planeStage.plane.ground) {
        // No constraint plane while ground-anchored; just the axis lock (if any).
        return Object.keys(lockPart).length > 0 ? lockPart : null
      }
      return {
        ...lockPart,
        constraintPlane: {
          point: this.planeStage.plane.origin,
          normal: this.planeStage.plane.normal,
        },
        // A plane-mode chain can HONOUR an off-plane point snap: the commit
        // re-homes onto a new sketch plane through the anchor and the
        // snapped point (`_commitPlaneSegment`), so a visible vertex on an
        // EARLIER sketch of this same chain — the chain's own origin after
        // two axis-locked re-homes, the 3d-line staircase — is a
        // legitimate target the frozen plane must not veto. Face mode
        // deliberately does NOT set this (above): a face path commits into
        // the face's own plane and cannot re-home, so an off-plane snap
        // there would be a lie.
        offPlanePoints: true,
      }
    }

    // Idle plane lock (design §5.2): the first click is FREE — no
    // constraint plane. The locked plane is derived FROM that click
    // (`_resolveClickTarget`), so constraining the snap here would be
    // circular. A lock also beats face pick / sketch-hover adoption, so
    // neither of those runs below while one is active.
    if (this.idlePlaneLock !== null) {
      return Object.keys(lockPart).length > 0 ? lockPart : null
    }

    // A Shift-pinned plane (planePin.ts) is a FIXED plane: the cursor is
    // held to it wherever it goes, so it constrains the snap outright.
    const pinned = this.pin.constraint()
    if (pinned !== null) return { ...lockPart, ...pinned }

    // Over nothing, the axis plane the view faces (picker step 7) is only
    // where a miss lands: it is never sent to the kernel as a constraint, so
    // a corner or edge anywhere in the scene still snaps (and then decides
    // the plane itself, steps 3-6).
    const hover = this._idleHoverResolution(ray)
    // Inside an entered object only its own faces take a click (`_currentMode`
    // stays in face mode there, and the hover patch shows nothing else), so
    // a sketch or plane from outside it must not filter the snap either.
    if (this._activeContext !== null && hover.onFace !== true) return Object.keys(lockPart).length > 0 ? lockPart : null
    if (hover.inferredAxis !== undefined) {
      return { ...lockPart, fallbackPlane: { point: hover.plane.origin, normal: hover.plane.normal } }
    }
    const plane = hover.plane
    if (!plane.ground) {
      // Only in X-ray may the hover reach hidden points through the face:
      // a hidden edge or corner starts the chain on the face it lies on
      // (`faceThrough`), any other hidden point is dropped onto the hovered
      // face and disclosed (`firstPointOnFace`). Wireframe has no faces to
      // adopt, so it keeps the plain plane filter here.
      return { ...lockPart, constraintPlane: { point: plane.origin, normal: plane.normal }, seeThroughPoints: pickRenderMode() === 'xray', offPlanePoints: true }
    }
    return Object.keys(lockPart).length > 0 ? lockPart : null
  }

  /**
   * The plane an idle click at `ray` would land on — the hovered eligible
   * face's, a hovered non-ground sketch's, else the ground — as a
   * `DrawPlane`, and the plane a Shift press pins (`_trackIdleHover`
   * records it into `pin` with the hover point). Falls back to the ground
   * plane for a stale face (no world normal), matching `_currentMode`'s
   * miss.
   */
  private _idleHoverPlane(ray: Ray, snap: Snap | null = null): DrawPlane {
    return this._idleHoverResolution(ray, snap).plane
  }

  /** `_idleHoverPlane` with how it was decided: `inferredAxis` is set
   *  only when nothing was under the cursor and the plane is the axis
   *  plane the view faces (picker step 7, `resolveIdleDrawTarget`);
   *  `onFace` only when a face decided it (steps 3, 5, 6). */
  private _idleHoverResolution(ray: Ray, snap: Snap | null = null): IdleHoverResolution {
    // Hovering an object's edge or corner: the plain ray pick misses there
    // (strict at the boundary), so the ranked boundary pick answers which
    // face the point belongs to — a Shift press over a wall's edge
    // midpoint pins that WALL, not the ground the miss fell through to.
    if (snapOnObjectBoundary(snap)) {
      const through = this._facePickAt(snap, ray)
      if (through !== null) {
        const drawPlane = drawPlaneThrough(through.point, through.normal)
        const detail = this._pickCache.throughDetail(through)
        if (drawPlane !== null) {
          return {
            plane: drawPlane,
            onFace: true,
            face: { object: through.object, face: through.face, instance: detail?.instance ?? this._activeInstance, boundary: true, offObject: detail?.offObject ?? false },
          }
        }
      }
    }
    const eligible = this._eligiblePickFor(ray)
    if (eligible !== null && !this._faceGivesWay(eligible.object, eligible.face, snap, ray)) {
      const plane = this._worldFacePlane(eligible.object, eligible.face)
      if (plane !== null) {
        const drawPlane = drawPlaneThrough(plane.point, plane.normal)
        if (drawPlane !== null) {
          return { plane: drawPlane, onFace: true, face: { object: eligible.object, face: eligible.face, instance: this._activeInstance, boundary: false, offObject: false } }
        }
      }
    }
    return this._resolveIdleTarget(ray, snap)
  }

  /** What step 7 of the idle picker inferred at this hover, or null when
   *  anything else decided: a face, an edge or corner, a sketch, or the
   *  plain ground. */
  private _inferredAt(ray: Ray, snap: Snap | null): { axis: 0 | 1 | 2; plane: DrawPlane; ray: Ray } | null {
    if (this._view === null || this._currentMode(ray, snap) === 'face') return null
    const resolved = this._resolveIdleTarget(ray, snap)
    return resolved.inferredAxis === undefined ? null : { axis: resolved.inferredAxis, plane: resolved.plane, ray }
  }

  /** The reference-line snap the idle hover and the first click share
   *  (`resolveIdleReference`): the dwell ring's lines on the plane the click
   *  would freeze. */
  private _idleReferenceAt(snap: Snap | null, ray: Ray): DrawCursor | null {
    if (this.refs.dwellPoints.length === 0) return null
    const target = this._resolveClickTarget(snap, ray)
    if (target === null) return null
    const before = this._snapProjected
    const cursor = this._planeCursor(snap, ray, target.plane)
    const projected = this._snapProjected
    this._snapProjected = before
    if (cursor === null) return null
    return resolveIdleReference(this.refs, this.wasmScene, { snap, cursor, plane: target.plane, projected })
  }

  /** Idle hover bookkeeping: the hover point for the plane cue (arrow lock
   *  and Shift pin previews both draw through it) and, for the pin, the
   *  plane the next click would land on (`_idleHoverPlane`). */
  private _trackIdleHover(snap: Snap | null, ray: Ray): void {
    this._snapProjected = false
    this._idleProjected = false
    this._idleInferred = null
    this._planeTracker.clearHover()
    // A lock or pin skips every face pick below (it beats face mode), yet
    // the boundary pick's hover memory (`FacePickCache`, view-plane design
    // §4.2 rule 2) must keep following the cursor, or a release at a corner
    // would remember the face it was over before the lock. The pick itself
    // is discarded; a boundary snap never feeds the memory.
    if ((this.idlePlaneLock !== null || this.pin.current !== null) && !snapOnObjectBoundary(snap)) this._eligiblePickFor(ray)
    if (snap === null) return
    if (this._currentMode(ray, snap) === 'face') {
      const face = this._facePickAt(snap, ray)
      if (face !== null) this._idleProjected = firstPointOnFace(this.wasmScene, face, this._activeInstance, snap, ray).projected
    } else if (this.idlePlaneLock === null && this.pin.current === null && isNamedPointSnap(snap)) {
      // Plane mode: what the first click would do with a named point. In the
      // air it starts there (not projected); hidden behind the picked plane
      // it drops onto it (projected). Asked of `_planeCursor` itself, which
      // keeps this in step with the click.
      this._planeCursor(snap, ray, this._idleHoverPlane(ray, snap))
      this._idleProjected = this._snapProjected
      this._snapProjected = false
    }
    const through: V3 = [snap.x, snap.y, snap.z]
    this._lastIdleHoverPoint = through
    if (this.idlePlaneLock === null) this.pin.trackHover(this._idleHoverPlane(ray, snap), through)
    this._idleInferred = this.idlePlaneLock === null && this.pin.current === null ? this._inferredAt(ray, snap) : null
    if (this.idlePlaneLock === null && this.pin.current === null) this._planeTracker.trackIdle(this.wasmScene, this._idleHoverResolution(ray, snap), ray, through, this._activeContext !== null)
    this.lastSnap = this._currentMode(ray, snap) === 'face' ? null : (this._idleReferenceAt(snap, ray)?.snap ?? null)
  }

  /**
   * The plane state the view die, its pips and the cursor cue read
   * (`Tool.drawPlaneState`, view-die design §3.4): the gesture's frozen
   * plane while one is under way, else the pin, the arrow lock, or the
   * plane the last idle hover resolved (kept while the pointer is off the
   * canvas). See `DrawPlaneTracker.state`.
   */
  drawPlaneState(): DrawPlaneState {
    const frame = getDrawingAxes(this.wasmScene)
    let anchored: DrawPlane | null = null
    if (!this._dragDone && this.faceStage.kind === 'anchored') anchored = faceStageDrawPlane(this.faceStage.planePoint, this.faceStage.normal)
    else if (!this._dragDone && this.planeStage.kind === 'anchored') anchored = this.planeStage.plane
    return this._planeTracker.state({
      anchored,
      lock: this.idlePlaneLock,
      // A pin through a named point off it reports the lifted plane a
      // first click there starts on (`pinnedPlaneThrough`).
      pinned: this.pin.current === null ? null : pinnedPlaneThrough(this.pin.current.plane, this._lastIdleHoverPoint ?? this.pin.current.through),
      lockHover: this._lastIdleHoverPoint,
      fallback: idleFallbackPlane(frame, this._view),
      frame,
    })
  }

  /**
   * Toggle the Shift pin exactly as a fresh Shift press would while idle
   * (the custom pip's click, view-die design §3.3): pins the tracked hover
   * plane, or releases the pin. Ignores the physical-Shift autorepeat guard,
   * which a click has nothing to do with. Does nothing mid-gesture.
   */
  togglePlanePin(): void {
    if (this.capturingInput() && !this._dragDone) return
    if (this.pin.toggle()) this._onPinChanged()
  }

  /** The plane `togglePlanePin` acts on right now: the pinned plane (it
   *  releases it), else the tracked hover plane (it pins it); null
   *  mid-gesture or before any hover. The custom pip is clickable only when
   *  this is a custom plane (view-die design §3.3). */
  pinnablePlane(): DrawPlane | null {
    if (this.capturingInput() && !this._dragDone) return null
    return this.pin.current?.plane ?? this.pin.tracked?.plane ?? null
  }

  /**
   * Whether `key` (an arrow) at the tool's current stage would RELEASE the
   * held plane lock rather than set one (the view die's pip tooltip says
   * "Release" only then, view-die design §3.3): the same arrow as the
   * active lock.
   */
  planeKeyReleases(key: string): boolean {
    const axis = arrowToAxis(key)
    if (axis === null || this.idlePlaneLock !== axis) return false
    if (!this.capturingInput() || this._dragDone) return true
    // Mid-chain an arrow locks the next segment's AXIS, never the plane.
    return false
  }

  /** The plane the view die's custom pip acts on (`customPipPlaneFor`):
   *  a pinned custom plane, a custom tracked hover, or the live custom
   *  candidate the pointer left on its way to the pip; null mid-gesture. */
  customPipPlane(): DrawPlane | null {
    if (this.capturingInput() && !this._dragDone) return null
    return customPipPlaneFor(this.wasmScene, this.pin, this._planeTracker)
  }

  /** Milliseconds until the custom pip's candidate expires, or null with
   *  no timed expiry pending: the host refreshes the pips then. */
  customPipTtl(): number | null {
    return this._planeTracker.customCandidateTtl()
  }

  /** The custom pip's click (`pinCustomPlane`): release the pin, else pin
   *  the custom candidate. Does nothing mid-gesture. */
  pinCustomCandidate(): void {
    if (this.capturingInput() && !this._dragDone) return
    if (pinCustomPlane(this.wasmScene, this.pin, this._planeTracker)) this._onPinChanged()
  }

  /** A pin set or released: it displaces an arrow lock (two shapes of the
   *  same choice), and the hover tracked under the old choice is stale, as
   *  is the custom pip's candidate. */
  private _onPinChanged(): void {
    this._planeTracker.clearCandidate()
    this.idlePlaneLock = null
    this._lastIdleHoverPoint = null
    this._idleInferred = null
  }

  /** The last placed point of whichever chain is currently anchored, or null. */
  private _currentAnchor(): [number, number, number] | null {
    if (this.faceStage.kind === 'anchored') {
      const { points } = this.faceStage
      return points[points.length - 1]
    }
    if (this.planeStage.kind === 'anchored') {
      return this.planeStage.anchor
    }
    return null
  }

  /** Optional richer eligibility, injected by the Viewport (which knows the
   *  full group/instance context path the tool can't see). Null = the shared
   *  default policy in faceDraw.ts. */
  private _faceEligible: FaceEligible | null = null
  setFaceEligibility(pred: FaceEligible | null): void {
    this._faceEligible = pred
  }

  /** Plain objects are directly drawable at the top level; inside an entered
   *  object context only that object's faces are ( scoped editing). Groups
   *  and Components keep their explicit editing step — see faceDraw.ts. */
  private _isEligible(objectHandle: bigint, instanceHandle: bigint | undefined): boolean {
    if (this._faceEligible !== null) return this._faceEligible(objectHandle, instanceHandle)
    return defaultFaceEligible(this.wasmScene, this._activeContext, objectHandle, instanceHandle)
  }

  /**
   * Resolve the plane/target an IDLE gesture would anchor onto at `ray`
   * (design §1/§4): a top-level `pick_sketch` hit whose plane is non-ground
   * adopts that sketch (SKETCH MODE); otherwise the ground plane (PLANE
   * MODE, today's behavior). Only reachable when `_currentMode` has already
   * ruled out face mode (which takes priority), so no `_activeContext`
   * re-check is needed here.
   */
  private _resolveIdleTarget(ray: Ray, snap: Snap | null = null): IdleDrawTarget {
    return resolveIdleDrawTarget(this.wasmScene, this._sketchPickCache, ray, this._editContext, () => ineligibleFacePlane(this.wasmScene, this._pickCache, ray, (o, i) => this._isEligible(o, i), snap), snapOnObjectBoundary(snap) ? `${snap.x},${snap.y},${snap.z}` : '', this._view, snap)
  }

  /**
   * Resolve the plane/target the FIRST click of a gesture anchors onto
   * (design §5.2): an ACTIVE idle plane lock beats face pick and
   * sketch-hover adoption — the locked plane passes through `snap`'s point
   * (free/unconstrained, per `snapConstraint`'s idle-lock branch above), so
   * clicking a solid's corner starts a vertical sketch at that corner.
   * Falls back to `_resolveIdleTarget` (face/sketch/ground) when no lock is
   * active. Returns `null` only when a lock is active but there's no snap
   * point yet (nothing to click through).
   */
  private _resolveClickTarget(snap: Snap | null, ray: Ray): IdleDrawTarget | null {
    const pinned = this.pin.clickTarget(this._editContext, snap)
    if (pinned !== null) return pinned
    return resolveClickDrawTarget(
      this.wasmScene, this._sketchPickCache, this.idlePlaneLock, snap, ray, this._editContext,
      () => ineligibleFacePlane(this.wasmScene, this._pickCache, ray, (o, i) => this._isEligible(o, i), snap),
      snapOnObjectBoundary(snap) ? `${snap.x},${snap.y},${snap.z}` : '',
      this._view,
    )
  }

  /** The cursor's position on `plane`. On the ground plane with NO active
   *  direction lock, this is EXACTLY `[snap.x, snap.y, 0]` (no basis math,
   *  snap required) — the legacy fast path, bit-identical to before this
   *  module existed. `this.lockAxis` is always null here at the very first
   *  click of a chain (`capturingInput()` gates every place that sets it),
   *  so an unanchored anchor point always takes this exact branch too.
   *
   *  On the ground plane WITH an active lock (`this.lockAxis !== null`,
   *  reachable only once a chain is anchored): the full snap, z included.
   *  A hard lock's resolved point can genuinely leave z = 0 (an up-arrow
   *  Z lock from a ground anchor is the canonical case — Kurt's "axis-lock
   *  at any point... it is the SketchUp way"); forcing it back to the
   *  anchor's own z made every such click collapse to zero length and get
   *  refused as degenerate (`_commitPlaneSegment`'s guard) — a silent
   *  no-op. Letting it through is safe: `_commitPlaneSegment` already
   *  detects a locked point that left the frozen plane and re-homes the
   *  chain onto a genuine new plane (`_rehomeChain`) instead of ever
   *  committing an off-plane point — the same machinery already proven for
   *  a locked segment leaving a non-ground frozen plane. When the lock
   *  direction happens to stay in-plane (e.g. an X/Y lock with the default
   *  unrotated drawing axes), the snap's z is exactly the anchor's z
   *  already, so this is bit-identical to the unlocked branch in that case.
   *
   *  On the ground plane with NO lock, but a snap straight above or below
   *  the chain's anchor (a Blue-axis inference, or any point vertically
   *  over it — GitHub #51a): the full snap too, as an implicit Blue lock.
   *  Flattening it would land exactly on the anchor, so the segment had no
   *  direction at all: a typed length did nothing and a click was refused
   *  as "the same point". Kept whole, it re-homes onto a vertical plane
   *  through `_commitPlaneSegment` exactly like the up-arrow lock.
   *
   *  On the ground plane, anchored, with NO lock and no held plane, a snap to
   *  a NAMED point (endpoint, midpoint, center, quadrant, intersection — a
   *  guide point is an endpoint) keeps its height too: a snap to a point is
   *  that point (wireframe-faces-and-solids design §2.2), and the chain
   *  re-homes onto the plane through it exactly as it does on any other
   *  plane. `_isStraightOverAnchor` is the special case of that which also
   *  covers the non-point Blue-axis inference. Every other off-plane snap
   *  (on an edge, on a face, on an axis) still drops onto the ground and
   *  says "projected", and so does every snap when the user holds the plane
   *  (Shift pin or arrow-key plane lock): a held plane never re-homes.
   *
   *  On any OTHER (non-ground) plane: the snap (already plane-constrained
   *  via `snapConstraint`) if present, else ray∩plane; a held plane drops an
   *  off-plane snap onto itself, disclosed (`cursorOnFrozenPlane`). */
  private _planeCursor(snap: Snap | null, ray: Ray, plane: DrawPlane): V3 | null {
    if (plane.ground) {
      if (snap === null) return null
      if (this._locked() || this._keepsOffPlaneSnap(snap)) {
        this._snapProjected = false
        return [snap.x, snap.y, snap.z]
      }
      // Records whether the z about to be discarded was actually carrying
      // information — see `snapProjected`. A named point within
      // `FACE_PLANE_EPS_M` of the ground is on it: its float noise is no
      // projection.
      this._snapProjected = snap.z !== 0 && !(isNamedPointSnap(snap) && Math.abs(snap.z) <= FACE_PLANE_EPS_M)
      return [snap.x, snap.y, 0]
    }
    // A plane the user holds (Shift pin or arrow lock) does not re-home: a
    // snap off it, a named point included, drops straight onto it and says
    // so (`cursorOnFrozenPlane`), as the other draw tools' frozen planes do.
    // A hard axis lock and a point straight over the anchor keep their full
    // snap, as on the ground.
    if (
      snap !== null &&
      this.planeStage.kind === 'anchored' &&
      this._planeHeld() &&
      !this._locked() &&
      !this._isStraightOverAnchor(snap)
    ) {
      const at = cursorOnFrozenPlane(snap, ray, plane.origin, plane.normal)
      this._snapProjected = at?.projected ?? false
      return at?.point ?? null
    }
    this._snapProjected = false
    if (snap !== null) return [snap.x, snap.y, snap.z]
    return pointOnPlane(ray, plane)
  }

  /** Whether the user chose the drawing plane (a Shift pin or an arrow-key
   *  plane lock), so the chain stays on it. */
  private _planeHeld(): boolean {
    return this.pin.current !== null || this.idlePlaneLock !== null
  }

  /** Whether an anchored ground chain keeps `snap`'s height instead of
   *  dropping it onto the ground: a named point (a snap to a point is that
   *  point, wireframe-faces-and-solids design §2.2) unless the plane is held,
   *  or a snap straight over the anchor (`_isStraightOverAnchor`). The first
   *  click of a chain never gets here with a named point in the air: the
   *  picker has already put its plane through the point. A named point
   *  within `FACE_PLANE_EPS_M` of the ground is on it: it drops to exactly
   *  z = 0, as Rectangle and Circle drop it (`namedPointLeavesPlane`), so
   *  float noise never re-homes the chain onto a skewed plane. */
  private _keepsOffPlaneSnap(snap: Snap): boolean {
    if (this.planeStage.kind !== 'anchored') return false
    if (this._isStraightOverAnchor(snap)) return true
    return !this._planeHeld() && isNamedPointSnap(snap) && Math.abs(snap.z) > FACE_PLANE_EPS_M
  }

  /** See `Tool.snapProjected`. Set by `_planeCursor` and `_faceCursor`,
   *  where the drawing plane replaces an off-plane snap (the ground drops its
   *  height; a face or sketch plane drops it straight onto itself). */
  snapProjected(): boolean {
    // Only a gesture under way projects anything: once the stage is back to
    // idle (a closed loop, Esc, a context change) the last verdict must not
    // ride along on ordinary hover cues. An idle hover reports what its
    // click would do (`_idleProjected`).
    const active = this.faceStage.kind !== 'idle' || this.planeStage.kind !== 'idle'
    return active ? this._snapProjected : this._idleProjected
  }

  /** Whether the idle hover's first click would drop its snap onto the
   *  hovered face (`firstPointOnFace`); set by `_trackIdleHover`. */
  private _idleProjected = false

  /** Whether `snap` sits straight above or below the anchored plane-mode
   *  chain's current point: flattened onto the ground it would coincide
   *  with the anchor, while its own height says it points somewhere real
   *  (see `_planeCursor`). False with no anchored plane chain (the first
   *  click always lands on the ground). */
  private _isStraightOverAnchor(snap: Snap): boolean {
    if (this.planeStage.kind !== 'anchored') return false
    const anchor = this.planeStage.anchor
    const flat: V3 = [snap.x, snap.y, anchor[2]]
    if (segmentLength(anchor, flat) > DEGENERATE_SEGMENT_EPS) return false
    return Math.abs(snap.z - anchor[2]) > DEGENERATE_SEGMENT_EPS
  }

  /** Whether the last `_planeCursor` / `_faceCursor` moved the snap onto its plane. */
  private _snapProjected = false

  /** Set when a single click closed a face loop (`_appendFacePoint`), so
   *  the `dblclick` that may follow it is consumed by `onDoubleClick`.
   *  Cleared by the next pointer move or press. */
  private _closedByClick = false

  /** Set when a click back on the last placed point finished the chain
   *  (`_finishOnReclick`), so the `dblclick` a quick double-click there
   *  still delivers is consumed by `onDoubleClick` rather than handed to the
   *  Viewport's enter-context gesture. That happens when the second press
   *  of a double-click reaches the tool: the Viewport's own click count
   *  (multiClick.ts) is deliberately stricter than the browser's, so a
   *  double-click with a long gap gets both presses routed AND a `dblclick`.
   *
   *  Unlike `_closedByClick`, a pointer move does not clear it: a hand
   *  resting on the mouse jitters between the press and the `dblclick`. It
   *  cannot go stale either: every press this tool receives clears it, and
   *  a later double-click's first press is one it receives — unless that
   *  press pairs with the finishing one, in which case the `dblclick` is
   *  this same gesture's. */
  private _finishedByReclick = false

  /**
   * A line drawn by click-drag-release (GitHub #52b, `onDragCommitted`): one
   * segment, and the chain is over — SketchUp's rule. The chain is still
   * held anchored underneath, ONLY so the retype window keeps working (a
   * length typed right after the release resizes the line, as after a
   * click, through the very same `_retypeLast` → `_relaySegment` path); to
   * the user the tool is idle: no rubber band, letter shortcuts are free
   * (`capturesKey`), and the first real pointer move, any press, an arrow
   * key or Shift ends the chain for good (`_dropDragDone`).
   */
  private _dragDone = false

  /** The line drawn by click-drag-release is settled: end the chain it
   *  kept for its retype window. True when there was one to end. */
  private _dropDragDone(): boolean {
    if (!this._dragDone) return false
    this._endChain()
    return true
  }

  /** Tool.settleForContextChange: a chain held only for its retype window
   *  ends (flushing its twin into the still-current context) so a context
   *  change can proceed. An anchored click-click chain is not settled. */
  settleForContextChange(): boolean {
    return this._dropDragDone()
  }

  /** Click-drag-release (Tool.onDragCommitted): the release just placed the
   *  segment's far end; a dragged line is one segment, so the chain ends —
   *  except for the retype window, see `_dragDone`. A release that
   *  committed nothing (refused, or no cursor on the plane) leaves the chain
   *  anchored exactly as a plain click would: the window is open only when
   *  this delivery placed a segment (the press closed any earlier one). */
  onDragCommitted(): void {
    if (!this.capturingInput()) return
    if (!this.retype.isOpen) return
    this._dragDone = true
    this._clearPreview()
    this.wasmScene.clear_transient_segments()
  }

  onPointerMove(snap: Snap | null, ray: Ray): void {
    this._planeTracker.move(ray)
    // A move along the very ray of the last press or move is no move: the
    // Viewport replays the hover at a parked pointer after the document
    // changes (the loop a click just closed included), and that replay
    // must not cancel the `dblclick` the closing press still owes.
    const last = this._lastPointerRay
    const sameRay = last !== null &&
      last.origin[0] === ray.origin[0] && last.origin[1] === ray.origin[1] && last.origin[2] === ray.origin[2] &&
      last.direction[0] === ray.direction[0] && last.direction[1] === ray.direction[1] && last.direction[2] === ray.direction[2]
    this._lastPointerRay = ray
    this._lastViewDir = ray.direction
    this.refs.observeHover(snap)
    this._lastRayDir = ray.direction
    if (!sameRay) this._closedByClick = false
    // The pointer moved on: the segment just placed is settled and a typed
    // length now means the next one (module doc — `RetypeSpec`).
    if (this.retype.isOpen && this._retypeRayDir !== null && this._retypeScreen === null) {
      const d = this._retypeRayDir
      const dot = d[0] * ray.direction[0] + d[1] * ray.direction[1] + d[2] * ray.direction[2]
      if (dot < RETYPE_POINTER_STILL_COS && !this._typingDragResize()) this.retype.close()
    }
    if (this._dragDone) {
      // Still inside the dragged line's retype window: nothing to preview.
      if (this.retype.isOpen) return
      this._dropDragDone()
    }
    if (this._currentMode(ray, snap) === 'face') {
      this._onPointerMoveFace(snap, ray)
    } else {
      this._onPointerMovePlane(snap, ray)
    }
  }

  /** A length half typed for a dragged line's resize. A pointer move must
   *  not close the window then: ending the dragged chain would throw the
   *  typed digits away. */
  private _typingDragResize(): boolean {
    return this._dragDone && this.typed !== ''
  }

  /** Screen-pixel companion to `onPointerMove` (Tool.onPointerScreenMove):
   *  the retype window's primary "has the pointer moved on?" test. */
  onPointerScreenMove(xPx: number, yPx: number): void {
    this._lastScreen = [xPx, yPx]
    if (this.retype.isOpen && this._retypeScreen !== null && !this._typingDragResize()) {
      if (Math.hypot(xPx - this._retypeScreen[0], yPx - this._retypeScreen[1]) > RETYPE_POINTER_STILL_PX) {
        this.retype.close()
        this._dropDragDone()
      }
    }
  }

  /**
   * Decide which mode governs the NEXT pointer event (same contract as
   * Rectangle/Circle/Polygon/Arc):
   *   - Already anchored in one mode: stick with it (mid-chain).
   *   - Inside an entered object context: always face mode — drawing stays
   *     scoped to that object's faces, so a click elsewhere is ignored by
   *     the face handler rather than falling through to a TOP-LEVEL plane
   *     sketch from inside the context.
   *   - Otherwise idle at top level: face mode if an eligible Object face is
   *     under the cursor (via `pick_face`), else plane mode (which itself
   *     resolves sketch-vs-ground via `_resolveIdleTarget`).
   */
  private _currentMode(ray?: Ray, snap: Snap | null = null): 'face' | 'plane' {
    if (this.faceStage.kind === 'anchored') return 'face'
    if (this.planeStage.kind === 'anchored') return 'plane'
    if (this._activeContext !== null) return 'face'
    // An active idle plane lock or Shift pin beats face pick and
    // sketch-hover adoption (design §5.2) — the user already chose a plane.
    if (this.idlePlaneLock !== null || this.pin.current !== null) return 'plane'
    if (ray === undefined) return 'plane'

    const face = this._facePickAt(snap, ray)
    if (face === null) return 'plane'
    return this._faceGivesWay(face.object, face.face, snap, ray) ? 'plane' : 'face'
  }

  /** Whether a snap to a named point in front of the hovered face's plane
   *  makes the face give way to the plane through the point
   *  (wireframe-faces-and-solids design §2.1, ruling R1). Never inside an
   *  entered Object, where the tool stays in face mode and the point drops
   *  onto the face, disclosed. */
  private _faceGivesWay(object: bigint, face: bigint, snap: Snap | null, ray: Ray): boolean {
    if (this._activeContext !== null || !isNamedPointSnap(snap)) return false
    const plane = this._worldFacePlane(object, face)
    return plane !== null && namedPointLeavesPlane(snap, ray, plane.point, plane.normal)
  }

  private _onPointerMovePlane(snap: Snap | null, ray: Ray): void {
    if (this.planeStage.kind !== 'anchored') {
      this._trackIdleHover(snap, ray)
      this._clearPreview()
      if (this.typed === '' && this._endedText === '') this.onMeasurementCb('')
      return
    }
    const { plane, anchor } = this.planeStage
    const resolved = this._resolvePlaneCursor(snap, ray, plane)
    if (resolved === null) {
      this.lastSnap = null
      this.endOn.clear()
      this._clearPreview()
      if (this.typed === '' && this._endedText === '') this.onMeasurementCb('')
      return
    }
    const { point: cursor, snap: effectiveSnap } = resolved
    this.lastSnap = this._namedForHold(effectiveSnap)
    this._lastPlaneCursor = cursor
    this._clearPreview()
    this.shiftHold.observe(anchor, cursor, this.lastSnap)
    this._drawRubberBandSegment(anchor, cursor, this._previewStyle(effectiveSnap, false))
    if (this._judgeEndOn(snap, ray, anchor, cursor)) this.endOn.show(this.preview, anchor)
    this._reportMeasurement(anchor, cursor)
    this._publishTransient()
  }

  private _onPointerMoveFace(snap: Snap | null, ray: Ray): void {
    // Face mode never re-interprets the cursor, so the cue path must see the
    // raw snap — not a from-point candidate left behind by a plane-mode chain
    // that has since been cancelled or closed.
    this.lastSnap = null
    if (this.faceStage.kind !== 'anchored') {
      this._trackIdleHover(snap, ray)
      this._clearPreview()
      if (this.typed === '' && this._endedText === '') this.onMeasurementCb('')
      return
    }
    const cursor = this._faceCursor(snap, ray)
    if (cursor === null) {
      this.endOn.clear()
      this._clearPreview()
      if (this.typed === '' && this._endedText === '') this.onMeasurementCb('')
      return
    }
    this._lastFaceCursor = cursor
    const shown = this._namedForHold(this._faceReferenceSnap ?? snap)
    this.lastSnap = this._faceReferenceSnap ?? (this.lockDir !== null ? shown : null)
    const { points } = this.faceStage
    const last = points[points.length - 1]
    this.shiftHold.observe(last, cursor, shown)
    this._clearPreview()
    const leaves = this._leavesFace(cursor)
    const style = this._previewStyle(shown, !faceDrawsDetached(this.wasmScene, this.faceStage.object))
    this._drawRubberBandSegment(last, cursor, leaves ? { ...style, color: cueColors().blocked } : style)
    if (this._judgeEndOn(snap, ray, last, cursor)) this.endOn.show(this.preview, last)
    this._reportMeasurement(last, cursor)
    this._publishTransient()
  }

  /**
   * The cursor's position on the locked face plane. Prefers the SNAPPED point
   * when one is available — the snap is already constrained to this face's
   * plane (see `snapConstraint`), so this is how the line snaps to the face's
   * edges/vertices/midpoints and honors an arrow/Shift axis lock. Falls back
   * to the raw ray∩plane intersection only when nothing snapped (e.g. the
   * cursor is past the face's extent). Returns null only if not face-anchored
   * or the ray is parallel to the plane.
   */
  private _faceCursor(snap: Snap | null, ray: Ray): V3 | null {
    this._faceReferenceSnap = null
    const cursor = this._faceCursorOnPlane(snap, ray)
    if (cursor === null || this.faceStage.kind !== 'anchored' || this._locked() || this.refs.edge === null) return cursor
    // The reference edge (`referenceEdge.ts`) offers a line along its run on
    // the face and one square to it, through the segment's start, as on a
    // plane chain. Both lie in the face's plane, so the chain stays on it. A
    // point that is off the face (`_snapProjected`) is not the engine's to
    // rank, so the lines then answer the plain cursor.
    const { points } = this.faceStage
    const hit = faceEdgeSnap(this.refs, {
      snap, cursor,
      plane: faceStageDrawPlane(this.faceStage.planePoint, this.faceStage.normal),
      anchor: points[points.length - 1],
      projected: this._snapProjected,
      frame: () => drawingFrame(this.wasmScene),
    })
    if (hit === null) return cursor
    this._snapProjected = false
    this._faceReferenceSnap = hit.snap
    return hit.point
  }

  /** `_faceCursor` before the reference edge: the cursor held to the face's
   *  plane. */
  private _faceCursorOnPlane(snap: Snap | null, ray: Ray): V3 | null {
    if (this.faceStage.kind !== 'anchored') return null
    const { planePoint, normal } = this.faceStage
    this._snapProjected = false
    if (snap === null) return rayPlaneIntersect(ray.origin, ray.direction, planePoint, normal)
    const p: V3 = [snap.x, snap.y, snap.z]
    if (this._locked()) return p
    if (this.faceStage.points.length !== 1) {
      // Later segments stay on the face (a face chain cannot re-home). The
      // snap is held to it, except where a non-occluding render mode
      // (X-ray, Wireframe) offers hidden geometry through it: that point
      // drops onto the face, and the cue says "projected".
      const at = cursorOnFrozenPlane(snap, ray, planePoint, normal)
      this._snapProjected = at?.projected ?? false
      return at?.point ?? null
    }
    // First segment, unlocked: the snap was not held to the adopted face
    // (`snapConstraint`). On that face's plane it is simply the cursor. Off
    // it, the point may be on the neighbouring face the anchor also lies on
    // — the face the user is actually drawing across — in which case the
    // chain moves there. Anything else (a corner of another object, empty
    // ground) is projected onto the adopted face along the ray, exactly as
    // the constraint would have placed it.
    const anchor = this.faceStage.points[0]
    if (Math.abs(dotV3(normal, [p[0] - anchor[0], p[1] - anchor[1], p[2] - anchor[2]])) <= ANCHOR_ON_PLANE_EPS_M) {
      return p
    }
    if (this._readoptFaceForPoint(p, ray, snap)) return p
    // The snapped point is not used (it is off the face); say so, as the
    // later segments do, rather than let the cue claim it.
    this._snapProjected = true
    return rayPlaneIntersect(ray.origin, ray.direction, planePoint, normal)
  }

  /**
   * Move a bare-anchor face chain onto the eligible face under `ray` when
   * that face's plane holds both the anchor and `p` (the point about to
   * become the second vertex) — the second point deciding which of an
   * edge's two faces the first click meant. False, and nothing changes,
   * when there is no such face.
   */
  private _readoptFaceForPoint(p: V3, ray: Ray, snap: Snap | null): boolean {
    if (this.faceStage.kind !== 'anchored') return false
    const anchor = this.faceStage.points[0]
    // A boundary snap asks the ranked pick for a face through BOTH points
    // (`_facePickAt`'s `also`) — the crossed edge's own faces, ranked, and
    // filtered to the one holding the anchor too. Any other snap takes the
    // plain pick and checks the same two-point containment against that
    // face's real plane.
    let eligible: FaceThroughPick | null
    if (snapOnObjectBoundary(snap)) {
      eligible = this._facePickAt(snap, ray, [anchor])
      if (eligible === null) return false
    } else {
      const plain = this._eligiblePickFor(ray)
      if (plain === null) return false
      if (plain.object === this.faceStage.object && plain.face === this.faceStage.face) return false
      const plane = this._worldFacePlane(plain.object, plain.face)
      if (plane === null) return false
      eligible = { ...plain, ...plane }
    }
    if (eligible.object === this.faceStage.object && eligible.face === this.faceStage.face) return false
    const off = (q: V3) => Math.abs(dotV3(eligible.normal, [q[0] - eligible.point[0], q[1] - eligible.point[1], q[2] - eligible.point[2]]))
    if (off(anchor) > ANCHOR_ON_PLANE_EPS_M || off(p) > ANCHOR_ON_PLANE_EPS_M) return false
    this.faceStage = {
      kind: 'anchored',
      object: eligible.object,
      face: eligible.face,
      normal: eligible.normal,
      planePoint: anchor,
      points: [anchor],
    }
    this._lastFaceCursor = null
    return true
  }

  /** A face's world-space plane (a point on it and its unit normal), through
   *  the active instance's pose when drawing inside one; null for a stale
   *  handle or a singular pose. */
  private _worldFacePlane(object: bigint, face: bigint): { point: V3; normal: V3 } | null {
    return worldFacePlane(this.wasmScene, object, face, this._activeInstance)
  }

  /**
   * Publish the in-progress geometry as transient snap candidates so the
   * line being drawn can snap to its own just-placed points (Phase B).
   *
   * - Nothing, in either mode: every placed segment is committed as its own
   *   draft, so the chain's points are real geometry the engine already
   *   offers to inference. (Face-mode chains used to publish their
   *   uncommitted points here.)
   *
   * The LIVE rubber-band segment (anchor → cursor) is deliberately NOT
   * published, in either mode. Its far endpoint IS the cursor of the
   * previous pointer move, which sits inside the next query's pick cone
   * almost by definition — so publishing it made the engine snap to the
   * tool's own feedback: a phantom "Endpoint" one frame behind the cursor,
   * at a point where no geometry exists. On a single plane the phantom hid
   * within the snap radius of the true cursor; on a re-homed chain it
   * reported (and committed) a ray∩frozen-plane point metres from the
   * visible target — the 3d-line staircase defect's lying "Endpoint".
   * A tool must never be offered its own rubber band as evidence.
   *
   * Always clears the previous publish first (replace semantics).
   */
  private _publishTransient(): void {
    this.wasmScene.clear_transient_segments()
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    // A press starts (or continues) a gesture: the custom pip's candidate
    // is spent.
    this._planeTracker.clearCandidate()
    // After a dragged line every press starts a new one.
    this._dropDragDone()
    if (!this.capturingInput()) this.shiftHold.reset()
    this._lastRayDir = ray.direction
    this._lastPointerRay = ray
    this._closedByClick = false
    this._finishedByReclick = false
    // A new press ends the window; the segment it places re-arms it.
    this.retype.close()
    this._dropEnded()
    // The phantom second pointerdown of a double-click (used to finish a
    // chain) is suppressed upstream in the Viewport by `ev.detail >= 2`, so a
    // genuine double-click places exactly one point then `onDoubleClick` ends
    // the chain. Every distinct click reaches here, regardless of cadence —
    // so a SLOW click back on the last point (which never produces a
    // `dblclick`) finishes the chain here instead (`_isReclick`).
    this._lastViewDir = ray.direction
    if (this._currentMode(ray, snap) === 'face') {
      this._onPointerDownFace(snap, ray)
    } else {
      this._onPointerDownPlane(snap, ray)
    }
  }

  /**
   * Typed VCB entry is available once the first point has been placed
   * (either plane or face mode) — mirrors RectangleTool.
   */
  /** The reference edge (`referenceEdge.ts`): while a shape is under way,
   *  an edge rested on for a second offers a line along it and one square
   *  to it through the anchor (`ReferenceLines.edge`). */
  referenceEdgeGesture(): ReferenceEdgeGesture | null {
    return this.capturingInput() ? {} : null
  }

  canSnapToEdge(dir: [number, number, number]): boolean {
    const plane = this.planeStage.kind === 'anchored' ? this.planeStage.plane
      : this.faceStage.kind === 'anchored' ? faceStageDrawPlane(this.faceStage.planePoint, this.faceStage.normal)
      : null
    return edgeUsableOn(dir, plane)
  }

  setReferenceEdge(ref: ReferenceEdge | null): void {
    this.refs.edge = ref?.dir ?? null
  }

  capturingInput(): boolean {
    return this.planeStage.kind === 'anchored' || this.faceStage.kind === 'anchored'
  }

  /**
   * True while a gesture is anchored OR an idle plane lock is armed — Escape
   * has tool-local work to do (clear the lock, or step the gesture back)
   * before a context-pop is appropriate (component-edit-parity.md phase A2;
   * see `toolHasArmedGesture` in tools/types.ts). `capturingInput()` alone
   * misses the idle-locked case: locked-but-idle is not "capturing input"
   * but IS armed for Escape's purposes.
   */
  hasArmedGesture(): boolean {
    if (this._endedText !== '') return true
    // A dragged line's held chain (`_dragDone`) is not armed: the tool reads
    // as idle to the host's guards (breadcrumbs, isolation, context pops).
    // Escape still reaches `onKey` whenever the host does not use it itself.
    // Exception: a dragged held segment still waiting out its retype window
    // is armed, so Escape reaches the tool and ends the chain with its twin
    // before the host pops the edit context.
    const anchored = this.capturingInput() && !this._dragDone
    const heldDragged = this._dragDone && this._held.length > 0
    return anchored || heldDragged || this.idlePlaneLock !== null || this.pin.current !== null
  }

  /** For the drag gate (Tool.gestureInFlight): the chain held only for a
   *  dragged line's retype window (`_dragDone`) is no gesture — the next
   *  press starts one, and may itself be dragged. */
  gestureInFlight(): boolean {
    return !this._dragDone && this.capturingInput()
  }

  /** Busy beginning (D26): the chain held anchored after a committed segment,
   *  with its retype window open and nothing typed, is no gesture to cancel;
   *  `cancel()` would close the window (D40). */
  busyCancels(): boolean {
    // Nothing is committed into a held document: held segments are dropped,
    // never flushed as a twin, whether or not cancel() is reached below. Its
    // only caller is the Viewport's busy-begin path (cancelForBusy).
    this._dropHeld()
    if (this.retype.isOpen && this.typed === '') {
      // The chain stays alive: taint it so it never twins, and keep a later
      // retype from restoring the held segments or recorded mark it dropped.
      this._chainRecorded = true
      this._busyTainted = true
      return false
    }
    return this.gestureInFlight()
  }

  /** Per-key capture (Tool.capturesKey): an anchored chain keeps the
   *  keyboard for a typed length, but Space still goes to Select unless a
   *  length is being typed (an imperial length such as `5' 2"` holds one).
   *  After a dragged line (`_dragDone`) only the retype buffer's keys are
   *  taken, as for a closed shape's idle retype window. */
  capturesKey(key: string): boolean {
    if (this._dragDone) {
      this._checkRetype()
      if (this.retype.status() === 'ended') return this.retype.endedCaptures(key)
      return this.retype.isOpen && idleRetypeCapturesKey(key, this.typed, isLengthInputKey)
    }
    if (key === ' ') return this.capturingInput() && this.typed !== ''
    return this.capturingInput()
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      if (this.retype.status() === 'ended') {
        this.retype.close()
        this._dropEnded()
      }
      // Esc from idle forgets the points the cursor rested on (design §3.2).
      if (!this.capturingInput()) this.refs.clearRing()
      // Idle with an active plane lock: Escape clears the lock FIRST — only
      // a second Escape (already idle, unlocked) falls through to today's
      // idle-Escape behavior (design §5.2).
      if (!this.capturingInput() && (this.idlePlaneLock !== null || this.pin.current !== null)) {
        this.idlePlaneLock = null
        this.pin.clear()
        this._lastIdleHoverPoint = null
        this._idleInferred = null
        return
      }
      this._onEscape()
      return
    }

    // Ended window: typed keys it takes show blocked (D39); the rest falls through.
    this._checkRetype()
    if (this.retype.status() === 'ended' && this.retype.endedCaptures(ev.key)) {
      this._showEnded(this.retype.endedKey(ev.key))
      return
    }

    // After a dragged line, only the retype buffer's keys belong to that
    // line; an arrow (a plane lock) is for the next one. Modifier keydowns
    // (Shift for a typed `"`) leave it alone.
    if (this._dragDone && (!this.retype.isOpen || ev.key.startsWith('Arrow'))) {
      this._dropDragDone()
    }

    if (!this.capturingInput()) {
      // Idle plane lock via arrow keys (design §5.2) — consumed by neither
      // hover nor preview, only by the next first click.
      if (ev.key === 'ArrowRight' || ev.key === 'ArrowLeft' || ev.key === 'ArrowUp' || ev.key === 'ArrowDown') {
        if (ev.repeat) return // a held key must not toggle the lock over and over
        this.idlePlaneLock = nextIdlePlaneLock(this.idlePlaneLock, ev.key)
        this.pin.clear() // an arrow lock displaces a Shift pin, and vice versa
        this._planeTracker.clearCandidate() // and ends the custom pip's candidate
        // A fresh/changed lock has no tracked hover yet (design §6 bullet 1).
        this._lastIdleHoverPoint = null
        this._idleInferred = null
      }
      return
    }

    // ── Axis lock via arrow keys (mirrors MoveTool) ──
    if (ev.key === 'ArrowRight' || ev.key === 'ArrowLeft' || ev.key === 'ArrowUp' || ev.key === 'ArrowDown') {
      if (ev.repeat) return // a held key must not toggle the lock over and over
      // Changing the axis lock is aiming the NEXT segment: the window on the
      // one just placed closes, so a typed length goes to the locked segment
      // through `_commitTyped` (which honours the lock via the live cursor).
      this.retype.close()
      const requested = arrowToAxis(ev.key)
      this.lockDir = null
      if (requested === null || requested === this.lockAxis) {
        // ArrowDown, or pressing same arrow again → clear lock
        this.lockAxis = null
      } else {
        this.lockAxis = requested
        this._readoptFaceForLock()
      }
      // An explicit arrow lock supersedes any Shift-held lock.
      this.shiftAxisLock = false
      // A changed lock is judged again at the next pointer event.
      this.endOn.clear()
      return
    }

    if (ev.key === 'Enter') {
      if (this.typed === '') {
        // Enter on an empty buffer finishes the chain without closing.
        this._endChain()
        return
      }
      const meters = parseTypedLength(this.typed)
      if (meters === null) {
        noteTypedAttempt()
        this.showTypedEntry()
      }
      else if (this.retype.isOpen) this._retypeLast(meters, this.typed)
      else this._commitTyped(meters)
      return
    }

    if (isEntryKey(this.typed, ev.key, isLengthInputKey)) {
      this.typed = typeInto(this.typed, ev.key, (b, k) => editLengthBuffer(b, k, getLengthUnit()))
      this.showTypedEntry()
    }
  }

  /**
   * A face chain that has only its anchor, locked to an axis that does not
   * lie in the adopted face, re-adopts the neighbouring face that holds
   * both the anchor and the lock — if the point just ahead along the lock
   * is on such a face.
   *
   * Why: the first click on an edge shared by two faces (the midpoint of a
   * box's top/west edge, say) adopts whichever face the pick ray hit first
   * — the west face as often as the top. Lock red from there and the
   * constraint plane (x = 0) is NORMAL to the lock: every candidate the
   * plane keeps projects onto the anchor and is culled, the resolver falls
   * back to the lock line's ray-nearest point, and the rubber band jumps
   * with camera parallax as the cursor moves along the top face's south
   * edge (playtest item 7). The user pressing → from that midpoint means
   * "draw along red on the top", so the top face is the plane to draw on.
   *
   * The probe is the pick the first click itself would have made a hair
   * further along the lock: a ray from the eye through the point
   * `READOPT_PROBE_M` past the anchor along the lock direction, run through
   * the same eligibility as every face pick. It must land on a face whose
   * plane contains the anchor and the lock direction; anything else (no
   * face there, a face that only shares the anchor) leaves the chain as it
   * was. Only the bare anchor re-adopts — once a segment is committed on a
   * face, the chain stays on that face (face mode never re-homes).
   */
  private _readoptFaceForLock(): void {
    if (this.faceStage.kind !== 'anchored' || this.faceStage.points.length !== 1) return
    if (this.lockAxis === null || this._cameraPos === null) return
    const frame = getDrawingAxes(this.wasmScene)
    const dir: V3 = [frame.x, frame.y, frame.z][this.lockAxis]
    if (Math.abs(dotV3(dir, this.faceStage.normal)) <= LOCK_IN_PLANE_EPS) return // the lock already lies in the face
    const anchor = this.faceStage.points[0]
    const probe: V3 = [
      anchor[0] + dir[0] * READOPT_PROBE_M,
      anchor[1] + dir[1] * READOPT_PROBE_M,
      anchor[2] + dir[2] * READOPT_PROBE_M,
    ]
    const toProbe = directionBetween(this._cameraPos, probe)
    if (toProbe === null) return
    const eligible = this._eligiblePickFor({ origin: this._cameraPos, direction: toProbe })
    if (eligible === null) return
    if (eligible.object === this.faceStage.object && eligible.face === this.faceStage.face) return
    const plane = this._worldFacePlane(eligible.object, eligible.face)
    if (plane === null) return
    const { normal } = plane
    if (Math.abs(dotV3(dir, normal)) > LOCK_IN_PLANE_EPS) return // that face cannot hold the lock either
    // The anchor must lie in the new face's own plane: a face with a
    // compatible normal somewhere else along the probe ray (a parallel
    // floor, another box's wall) is not the neighbour.
    const off = dotV3(normal, [anchor[0] - plane.point[0], anchor[1] - plane.point[1], anchor[2] - plane.point[2]])
    if (Math.abs(off) > ANCHOR_ON_PLANE_EPS_M) return
    this.faceStage = {
      kind: 'anchored',
      object: eligible.object,
      face: eligible.face,
      normal,
      planePoint: anchor,
      points: [anchor],
    }
    this._lastFaceCursor = null
  }

  typedEntry(): string {
    return this.typed
  }

  typedEntryClass(): EntryClass | null {
    return openEntryClass(this.typed, 'length')
  }

  showTypedEntry(): void {
    this._showReadout(this._typedReadout(), this._lastFaceCursor !== null && this._leavesFace(this._lastFaceCursor))
  }

  /** The measurement box, red for one reason at a time: text that does not
   *  read comes before the point being off the face. */
  private _showReadout(text: string, offFace: boolean): void {
    const blocked = typedEntryBlocked(this.typed, 'length')
    if (blocked !== undefined) this.onMeasurementRaw(this.sep.decorate(text), { blocked })
    else if (offFace) this._showOffFace(text)
    else this.onMeasurementCb(text)
  }

  shiftLockEngaged(): boolean {
    return this.capturingInput() && this.shiftAxisLock
  }

  /**
   * Shift-held axis lock (mirrors MoveTool's behavior): pressing Shift
   * while a chain is anchored and the live rubber-band direction has a
   * dominant axis locks to it; releasing Shift clears that lock. An explicit
   * arrow lock takes precedence and is left alone.
   */
  setShiftHeld(held: boolean): void {
    // After a dragged line Shift is an idle Shift: it toggles the plane pin
    // for the NEXT line (applied when its press arrives) and leaves the
    // dragged line's retype buffer alone — `36"` needs Shift for the quote.
    if (!this.capturingInput() || this._dragDone) {
      // Idle: Shift toggles the plane PIN (planePin.ts; GitHub issue 14) —
      // the plane the last hover recorded becomes the chain's drawing
      // plane until Shift is pressed again or Escape releases it. A pin
      // displaces an arrow-key lock (two shapes of the same choice).
      if (this.pin.setShiftHeld(held)) this._onPinChanged()
      return
    }
    this.pin.markShift(held) // keep the autorepeat guard honest, never toggle
    if (held) {
      // Typing a resize, Shift is only how `"` is typed: a lock would close
      // the window and send the length to a new segment.
      if (this.retype.isOpen && this.typed !== '') return
      if (this._locked()) return
      const anchor = this._currentAnchor()
      const shown = anchor === null ? null : this.shiftHold.shownFrom(anchor)
      const slant = shown === null ? null : offAxis(shown.dir, getDrawingAxes(this.wasmScene))
      if (shown !== null && slant !== null) {
        this.lockDir = slant
        this.lockDirKind = shown.kind
      } else {
        const axis = this._dominantAxis()
        if (axis === null) return
        this.lockAxis = axis
      }
      this.shiftAxisLock = true
      this.retype.close() // a Shift-lock aims the next segment — see the arrow branch
    } else if (this.shiftAxisLock) {
      this.lockAxis = null
      this.lockDir = null
      this.shiftAxisLock = false
    }
  }

  /** Whether a direction is locked, by an arrow or by Shift. */
  private _locked(): boolean {
    return this.lockAxis !== null || this.lockDir !== null
  }

  /** The engine calls a point on any locked line "on axis"; on a held
   *  direction that is no axis, the cue says what showed the direction. */
  private _namedForHold(snap: Snap | null): Snap | null {
    if (this.lockDir === null || snap?.kind !== 'on-axis') return snap
    const reference = this.lockDirKind === 'parallel' || this.lockDirKind === 'perpendicular'
    return { ...snap, kind: reference ? this.lockDirKind : 'plane' }
  }

  /** The locked direction, or null. */
  private _lockVector(): V3 | null {
    if (this.lockAxis === null) return this.lockDir
    const frame = getDrawingAxes(this.wasmScene)
    return [frame.x, frame.y, frame.z][this.lockAxis]
  }

  /**
   * An arrow-key axis lock covers ONE segment (R19, as in SketchUp): once a
   * segment is committed the lock releases, and the hint returns to the
   * plain "Click the next point". A Shift-held lock is the held key's own
   * and stays until Shift is released. Plane locks of the other draw tools
   * (idle `idlePlaneLock`, Rectangle's mid-gesture re-lock) are unaffected.
   */
  private _releaseArrowLock(): void {
    if (!this.shiftAxisLock) this.lockAxis = null
  }

  /** The drawing axis the current anchor→cursor segment is most aligned
   *  with, or null: the lock it becomes is read in the drawing frame. */
  private _dominantAxis(): 0 | 1 | 2 | null {
    const anchor = this._currentAnchor()
    if (anchor === null) return null
    const cursor = this.faceStage.kind === 'anchored'
      ? this._lastFaceCursor
      : this._lastPlaneCursor
    if (cursor === null) return null

    const d: V3 = [cursor[0] - anchor[0], cursor[1] - anchor[1], cursor[2] - anchor[2]]
    const frame = getDrawingAxes(this.wasmScene)
    const ax = Math.abs(dotV3(d, frame.x)), ay = Math.abs(dotV3(d, frame.y)), az = Math.abs(dotV3(d, frame.z))
    const max = Math.max(ax, ay, az)
    if (max < 1e-9) return null
    if (max === ax) return 0
    if (max === ay) return 1
    return 2
  }

  /**
   * Double-click ends the current chain (keeping committed geometry), same
   * as Enter-on-empty-buffer/Escape. Returns true (handled) only while a
   * chain is actually in progress, so an idle Line tool still falls through
   * to the Viewport's default "enter context" double-click gesture.
   */
  onDoubleClick(_snap: Snap | null, _ray: Ray): boolean {
    // The dblclick of a double-click whose FIRST press already closed a
    // face loop (`_appendFacePoint`): the chain is gone by now, but the
    // gesture was this tool's, so it must not fall through to the host's
    // enter-context / group-session double-click.
    if (this._closedByClick) {
      this._closedByClick = false
      return true
    }
    // Likewise the dblclick of a double-click whose second press already
    // finished the chain by landing on its last point (`_finishOnReclick`).
    if (this._finishedByReclick) {
      this._finishedByReclick = false
      return true
    }
    if (!this.capturingInput()) return false
    this._endChain()
    return true
  }

  /** The typed-buffer readout, suffixed for metric formats (imperial tokens
   * like `'`/`"` are already visible in the buffer itself). */
  private _typedReadout(): string {
    return typedLengthReadout(this.typed)
  }

  /** Escape: first ends the in-progress chain (keeping committed geometry);
   * a second Escape (already idle) is a full cancel(). */
  private _onEscape(): void {
    if (this.planeStage.kind === 'anchored' || this.faceStage.kind === 'anchored') {
      this._endChain()
    } else {
      this.cancel()
    }
  }

  /**
   * End the current chain WITHOUT discarding committed sketch geometry —
   * just resets the tool to idle, ready to start a new line. Every segment
   * was already committed as it was placed, in both modes.
   */
  private _endChain(): void {
    this.endOn.clear()
    this._flushHeld()
    this._dragDone = false
    this.retype.close()
    this._endedText = ''
    // Idle hovers never run `_planeCursor`, so a "projected" verdict left
    // by a ground chain's last hover would otherwise stick to every chip
    // until the tool changed — "Ground projected" included.
    this._snapProjected = false
    this.planeStage = { kind: 'idle' }
    this.faceStage = { kind: 'idle' }
    this.typed = ''
    this._lastPlaneCursor = null
    this._lastFaceCursor = null
    this._prevSegmentDir = null
    this._chainVertices = []
    this.refs.endGesture()
    this._resetChainLatch()
    this.lockAxis = null
    this.lockDir = null
    this.shiftAxisLock = false
    this._clearPreview()
    this.onMeasurementCb('')
    this.wasmScene.clear_transient_segments()
  }

  /** Note a committed segment of the chain: a segment that recorded a step
   *  taints the chain (its held segments go), one that recorded nothing is
   *  held for the chain's twin (D6). */
  private _noteSegment(recorded: boolean, a: V3, b: V3): void {
    this._lastSegHeld = !recorded
    if (recorded) {
      this._chainRecorded = true
      this._held = []
    } else if (!this._chainRecorded) {
      this._held.push({ a, b })
    }
  }

  /** Forget the held segments and the chain's recorded mark. */
  private _dropHeld(): void {
    this._held = []
    this._chainRecorded = false
    this._busyTainted = false
    this._lastSegHeld = false
  }

  /** The chain ends: when every segment was held, commit them as one draft
   *  flagged to twin, on the chain's plane or face. Must run while the stage
   *  is still anchored. A chain with any recorded segment drops them. */
  private _flushHeld(): void {
    const held = this._held
    const recorded = this._chainRecorded
    this._dropHeld()
    if (recorded || held.length === 0) return
    const label = t({ context: 'tool', message: 'Line' })
    const body = (d: bigint): void => {
      for (const seg of held) addDraftSegment(this.wasmScene, d, seg.a, seg.b)
    }
    try {
      let outcome: ReturnType<typeof runDraft<void>>
      if (this.planeStage.kind === 'anchored') {
        const { plane, target } = this.planeStage
        const detached = this.chainDetached === true
        const liveSketch = detached ? this._liveChainSketch() : null
        const draftTarget = liveSketch !== null
          ? this._chainSketchTarget(liveSketch, target.instance)
          : draftTargetFromSketchTarget(target, detached, plane)
        outcome = runDraft(this.wasmScene, draftTarget, label, body, { twinIfUnchanged: true })
      } else if (this.faceStage.kind === 'anchored') {
        const { object, face, planePoint, normal } = this.faceStage
        const detached = this.chainDetached === true
        const liveSketch = detached ? this._liveChainSketch() : null
        const faceTarget: DraftTarget = liveSketch !== null
          ? this._chainSketchTarget(liveSketch, this._activeInstance)
          : { kind: 'face', object, face, instance: this._activeInstance, ...(detached ? { detached: true as const } : {}) }
        try {
          outcome = runDraft(this.wasmScene, faceTarget, label, body, { twinIfUnchanged: true })
        } catch (err) {
          const basis = facePlaneBasis(normal)
          if (parseKernelErrorCode(err) !== 'UnknownFace' || basis === null) throw err
          outcome = runDraft(this.wasmScene, {
            kind: 'plane',
            plane: { origin: planePoint, normal, u: basis.u, v: basis.v, ground: isGroundPlane(planePoint, normal) },
            instance: this._activeInstance,
            ...(detached ? { detached: true as const } : {}),
          }, label, body, { twinIfUnchanged: true })
        }
      } else {
        return
      }
      refreshAfterDraft(outcome.report, {
        onToast: (m) => this.onToast(m),
        onObject: (o) => this.onFaceImprint(o),
        onSketch: (sketch) => this.onCommit(sketch),
      })
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
    }
  }

  /** The chain is over: the next chain latches Detached afresh. */
  private _resetChainLatch(): void {
    this.chainDetached = null
    this.chainForced = false
    this.chainSketch = null
  }

  /**
   * Whether the chain being drawn is detached, latching the mode at the
   * chain's first commit (D12). The caller undoes the latch with
   * `_unlatchIfFirst` when that first commit is refused. `force` latches a
   * chain detached regardless of the toggle: a face chain on a locked Object
   * (its face is never imprinted; the kernel opens a free sketch there).
   */
  private _latchChain(force = false): boolean {
    if (this.chainDetached === null) {
      this.chainDetached = this.sep.on || force
      this.chainForced = force
    }
    return this.chainDetached
  }

  /** The live detached sketch the chain continues into, or null (none yet,
   *  or it vanished — an undo removed it — in which case the next segment
   *  starts a fresh detached sketch). */
  private _liveChainSketch(): bigint | null {
    if (this.chainSketch === null) return null
    if (this.wasmScene.sketch_plane(this.chainSketch) === undefined) this.chainSketch = null
    return this.chainSketch
  }

  /** Continue into the chain's detached sketch: its own drafting context. */
  private _chainSketchTarget(sketch: bigint, instance: bigint | null): DraftTarget {
    return {
      kind: 'ctx',
      ctx: JSON.stringify({ sketch: Number(sketch), ...(instance !== null ? { instance: Number(instance) } : {}) }),
    }
  }

  /** Remember the sketch a detached chain's first segment created. */
  private _noteChainSketch(report: { sketches: bigint[] }): void {
    if (this.chainDetached === true && this.chainSketch === null && report.sketches.length > 0) {
      this.chainSketch = report.sketches[0]
    }
  }

  /** The chain latch as it stands now, for a retypeable segment's spec. */
  private _latchSnapshot(): Pick<ChainLatch, 'chainDetachedBefore' | 'chainSketchBefore' | 'heldBefore' | 'recordedBefore'> {
    return {
      chainDetachedBefore: this.chainDetached,
      chainSketchBefore: this.chainSketch,
      heldBefore: [...this._held],
      recordedBefore: this._chainRecorded,
    }
  }

  /**
   * Whether a click that resolved to `point` is a click back ON `last`, the
   * chain's last placed point: the point is `last` (within the kernel's own
   * coincidence line, `DEGENERATE_SEGMENT_EPS`) AND the pick ray actually
   * passes over it (within the same pixel radius the from-point inference
   * acquires at, `ReferenceLines.tolerance`). Such a click finishes the chain
   * (`_finishOnReclick`), as a double-click does, at any pace.
   *
   * The ray test keeps the honest refusal for the other way a click can
   * land on `last`: a snap that collapses back onto it while the cursor is
   * visibly elsewhere (tool-parity playtest-2 defect — an inference
   * candidate for an axis the cursor never moved along). Finishing the chain
   * there would swallow a click the user meant to place; it toasts instead.
   */
  private _isReclick(point: V3, last: V3, ray: Ray, snap: Snap | null): boolean {
    if (segmentLength(point, last) > DEGENERATE_SEGMENT_EPS) return false
    const d = ray.direction
    const dLen = Math.hypot(d[0], d[1], d[2])
    if (!(dLen > 0)) return false
    const w: V3 = [last[0] - ray.origin[0], last[1] - ray.origin[1], last[2] - ray.origin[2]]
    const t = dotV3(w, d) / dLen
    if (t < 0) return false // behind the eye
    const off = Math.sqrt(Math.max(0, dotV3(w, w) - t * t))
    // The snap service HOLDS an acquired endpoint while the pointer drifts
    // within its break radius, and the cue keeps showing that point: a click
    // on a held endpoint snap that is the last point is a click on the point
    // anywhere inside that hold.
    // Without a live pixel scale the hold cannot be measured here, and the
    // snap service has already enforced it.
    const held = snap !== null && snap.kind === 'endpoint' &&
      segmentLength([snap.x, snap.y, snap.z], last) <= DEGENERATE_SEGMENT_EPS
    if (held && !this.refs.scaleKnown) return true
    const radius = this.refs.tolerance(last) * (held ? SNAP_BREAK_RADIUS_PX / FROM_POINT_SNAP_PX : 1)
    return off <= radius
  }


  /** A click back on the last placed point (`_isReclick`): end the chain,
   *  keeping everything committed, with no toast — the same finish as Enter
   *  on an empty buffer or a double-click. A chain with only its first
   *  point placed just ends. */
  private _finishOnReclick(): void {
    this._endChain()
    this._finishedByReclick = true
  }

  cancel(): void {
    this.endOn.clear()
    // A tool change (or any cancel) ends the chain like Escape does.
    this._flushHeld()
    this._planeTracker.clearIdle()
    this._dragDone = false
    this.retype.close()
    this._endedText = ''
    this._closedByClick = false
    this._finishedByReclick = false
    this._snapProjected = false
    this.planeStage = { kind: 'idle' }
    this.faceStage = { kind: 'idle' }
    this.typed = ''
    this._lastPlaneCursor = null
    this._lastFaceCursor = null
    this._prevSegmentDir = null
    this.lastSnap = null
    this._chainVertices = []
    this._resetChainLatch()
    this.lockAxis = null
    this.lockDir = null
    this.shiftAxisLock = false
    this.idlePlaneLock = null
    this.pin.clear()
    this._lastIdleHoverPoint = null
    this._idleInferred = null
    this._clearPreview()
    this.onMeasurementCb('')
    this.wasmScene.clear_transient_segments()
  }

  /** The tool became the active one: the points the cursor rested on while
   *  another tool (or an earlier use of this one) was active are forgotten
   *  (reference points, design §3.2). */
  activate(): void {
    this.refs.clearRing()
  }

  /**
   * A new/loaded document replaced the Scene, so reset to idle. The Viewport calls this from `notifyLoaded`.
   * Re-pressing the Line shortcut while Line is already active does NOT
   * recreate the tool, so this hook — not tool re-instantiation — is what
   * clears the stale handles.
   */
  onDocumentReset(): void {
    this._dropHeld()
    this._planeTracker.reset()
    this.cancel()
    this.refs.clearRing()
    this.sep.reset()
    // A new document's handles can reuse the old one's: no memoized pick
    // or hover memory may outlive it.
    this._pickCache.clear()
  }

  /** Ctrl/Cmd clean tap (Viewport-driven; a bare Ctrl never reaches onKey):
   *  flip Detached. A chain already under way keeps the mode it latched at
   *  its first segment (D12); the tap applies to the next one. */
  toggleDetached(): void {
    this.sep.toggle()
  }

  /** Whether Detach is on. */
  get detachedOn(): boolean {
    return this.sep.on
  }

  /**
   * Kernel history changed (undo/redo, any entry point — `types.ts`'s
   * `onHistoryChanged` doc). `_chainVertices` describes segments this SAME
   * chain has already committed, purely so the cross-sketch coincidence
   * check (`_commitPlaneSegment`'s "spans two planes" toast) can tell a
   * phantom coincidence from a real one; an undo can remove the very
   * segment a cached vertex came from, and a phantom entry then misfires
   * the toast against a perfectly legitimate close (tool-parity DELTA
   * review finding 2). Dropping the whole cache is the safe direction: the
   * worst case is a missed toast right after an undo (the kernel is still
   * the actual authority on whether a close succeeds), never a wrongly
   * refused one. The gesture itself is untouched — `planeStage`/
   * `faceStage` stay anchored, so the chain keeps drawing from wherever it
   * was; only this derived bookkeeping is invalidated. The one exception
   * is a chain whose surface is gone or has moved: its next click could
   * only be refused, so it ends here, keeping an idle lock or pin.
   */
  onHistoryChanged(): void {
    this._chainVertices = []
    // Held segments describe a document state undo or redo has left. The
    // recorded mark stays: a chain that recorded anything makes no twin (D6).
    this._held = []
    this._lastSegHeld = false
    // A detached chain draws on its plane alone: a removed sketch ends nothing.
    if (this.planeStage.kind === 'anchored' && (this.chainDetached ?? this.sep.on)) {
      this.planeStage = { ...this.planeStage, target: withoutStaleSketch(this.wasmScene, this.planeStage).target }
    }
    if (!this._anchorStands()) this._endChain()
    else if (this.capturingInput() && !this._dragDone) {
      // The chain goes on, so a length typed now is its next segment's, not
      // a late one for the segment the step took.
      this.retype.close()
      this._dropEnded()
    }
  }

  /** Whether the chain's surface is still where the chain froze it. A face
   *  handle that is gone from a live Object still counts: the chain goes on
   *  with the face's plane (`_commitFaceSegment`). */
  private _anchorStands(): boolean {
    if (this.faceStage.kind === 'anchored') {
      return heldFaceStands(this.wasmScene, this.faceStage, this._activeInstance) ||
        onlyFaceGone(this.wasmScene, this.faceStage)
    }
    return this.planeStage.kind !== 'anchored' || heldPlaneStands(this.wasmScene, this.planeStage)
  }

  /** Report the live segment-length measurement from the last point to the cursor. */
  private _reportMeasurement(last: V3, cursor: V3): void {
    if (this._endedText !== '') return
    const text = this.typed !== '' ? this._typedReadout() : formatLength(segmentLength(last, cursor))
    this._showReadout(text, this._leavesFace(cursor))
  }

  /**
   * The point a CLICK commits: for a free pick, `from` + the cursor's
   * direction × the length the measurement box shows — exactly what typing
   * that length would place (`_commitTyped`). A hard snap, or a degenerate
   * displayed length, keeps the raw point (see displayedValue.ts).
   */
  private _displayedEnd(from: V3, point: V3, snap: Snap | null, chain: readonly V3[]): V3 {
    if (!isFreePick(snap, from)) return point
    // A click that lands exactly on a vertex this chain already placed (the
    // closing click) is a hard pick whatever the snap kind says.
    if (chain.some((v) => segmentLength(v, point) <= DEGENERATE_SEGMENT_EPS)) return point
    const dir = directionBetween(from, point)
    if (dir === null) return point
    const len = displayedLength(segmentLength(from, point))
    if (!(len > 0)) return point
    return pointAlong(from, dir, len)
  }

  /**
   * A typed length whose end lands within the snap aperture of the chain's
   * first point closes the chain on that point exactly, as a click there
   * would: the typed length is the length to the START, give or take what a
   * hand could not hit. `first` is null while the chain is too short to close.
   */
  private _closeOnChainStart(first: V3 | null, endpoint: V3): V3 {
    if (first === null) return endpoint
    return segmentLength(first, endpoint) <= this.refs.tolerance(first) ? first : endpoint
  }

  /**
   * Commit a segment of the exact typed length from the last placed point,
   * along normalize(cursor - last) or, under an axis lock, along the locked
   * axis on the cursor's side (as Move does): a lock seen end-on leaves the
   * cursor on the anchor, and the lock alone still says where to go. With
   * no lock and no direction at all (the cursor never moved off the anchor)
   * it says so rather than doing nothing.
   */
  private _commitTyped(distance: number): void {
    // A typed zero would place the last point again: say so in terms of
    // what was typed, not as a click on the same point.
    if (Math.abs(distance) <= DEGENERATE_SEGMENT_EPS) {
      this.onToast(zeroLengthMessage())
      this.typed = ''
      this.onMeasurementCb('')
      return
    }
    if (this.planeStage.kind === 'anchored') {
      const { plane, target, anchor } = this.planeStage
      // Hover, click, and typed length all read the same `_planeCursor`, which keeps a snap straight over the anchor, so the three agree.
      const cursor = this._lastPlaneCursor ?? anchor
      const dir = this._typedDirection(anchor, cursor)
      if (dir === null) {
        this.onToast(noDirectionMessage())
        return
      }
      const first = this._chainVertices.length >= 3 ? this._chainVertices[0].point : null
      const endpoint = this._closeOnChainStart(first, pointAlong(anchor, dir, distance))
      // The typed length is the way past an end-on lock: once it is tried,
      // committed or refused by the kernel, the cue clears and the next
      // pointer event judges the state again. A zero or no direction (above)
      // never reaches here and leaves it as it was.
      this._commitPlaneSegment(plane, target, anchor, endpoint)
      this.endOn.clear(this.preview)
    } else if (this.faceStage.kind === 'anchored') {
      const { points } = this.faceStage
      const last = points[points.length - 1]
      const cursor = this._lastFaceCursor ?? last
      const dir = this._typedDirection(last, cursor)
      if (dir === null) {
        this.onToast(noDirectionMessage())
        return
      }
      const first = points.length >= 3 ? points[0] : null
      const endpoint = this._closeOnChainStart(first, pointAlong(last, dir, distance))
      // The box shows the blocked length; it stays for Backspace or an
      // unlock.
      if (this._leavesFace(endpoint)) {
        this._showOffFace(this._typedReadout())
        return
      }
      // Clears whether the point commits or is refused (see plane mode).
      this._appendFacePoint(endpoint)
      this.endOn.clear(this.preview)
    }
  }

  /** The direction a typed length runs from `from`: the locked axis on the
   *  cursor's side under a lock, else toward the cursor (null on it). */
  private _typedDirection(from: V3, cursor: V3): V3 | null {
    const lock = this._lockVector()
    return lock === null ? directionBetween(from, cursor) : lockedTypedDirection(lock, from, cursor)
  }

  // ------------------------------------------------------------------ plane mode

  private _onPointerDownPlane(snap: Snap | null, ray: Ray): void {
    if (this.planeStage.kind === 'idle') {
      // First click: resolve (and freeze) the plane/target, then set anchor
      // — no segment to commit yet.
      const resolved = this._resolveClickTarget(snap, ray)
      if (resolved === null) return
      const { plane, target } = resolved
      const anchor = this._idleReferenceAt(snap, ray)?.point ?? this._planeCursor(snap, ray, plane)
      if (anchor === null) return

      this.planeStage = { kind: 'anchored', plane, target, anchor }
      this.refs.beginGesture(this.wasmScene, snap, anchor, ray)
      this._prevSegmentDir = null
      this._chainVertices = []
      this._lastPlaneCursor = null
      this.typed = ''
      this.onMeasurementCb('')
      this._publishTransient()
    } else {
      const { plane, target, anchor } = this.planeStage
      // Same resolve the preview just showed (`_onPointerMovePlane`), so a
      // click lands exactly on the from-point candidate the chip/preview
      // promised — never the raw, un-inferred point underneath it.
      const resolved = this._resolvePlaneCursor(snap, ray, plane)
      if (resolved === null) return
      // An end-on lock with nothing hovered: blocked before the click, and
      // the click does nothing (no toast, nothing placed).
      if (this._judgeEndOn(snap, ray, anchor, resolved.point)) {
        this.endOn.show(this.preview, anchor)
        return
      }
      const end = this._displayedEnd(anchor, resolved.point, resolved.snap, this._chainVertices.map((v) => v.point))
      if (this._isReclick(end, anchor, ray, snap)) {
        this._finishOnReclick()
        return
      }
      this._commitPlaneSegment(plane, target, anchor, end)
    }
  }

  /**
   * Re-home the chain (tool-parity playtest2 §2b) when a locked segment's
   * endpoint has left the CURRENT frozen plane: finalize the sketch as it
   * stands (its already-committed segments stay exactly where they are —
   * nothing further is added to it) and resolve a NEW plane through
   * `anchor` that genuinely contains the segment being drawn, so the point
   * can commit instead of being refused.
   *
   * The new plane is chosen per the design: the plane spanned by the
   * PREVIOUS segment's direction and this one, when the two aren't
   * parallel (keeps an L-shaped chain coplanar, so it can still close a
   * region); otherwise the view-facing plane containing this segment's
   * direction (`rehomePlaneNormal`, lineInput.ts — pure, unit-tested on its
   * own). The returned `target` is an ordinary PLANE-mode target
   * (`SketchTarget.plane`), so the caller's `runDraft` simply opens a draft
   * on it like any other plane-mode commit. A re-homing commit therefore
   * costs no surprise extra undo step: Cmd+Z after it undoes exactly the one
   * segment just placed, same as undoing any other single LineTool segment.
   */
  private _rehomeChain(anchor: V3, cursor: V3): { plane: DrawPlane; target: SketchTarget } {
    // `cursor` was already confirmed non-degenerate with `anchor` by the
    // caller, so `directionBetween` cannot return null here.
    const segDir = directionBetween(anchor, cursor) ?? [0, 0, 1]
    const viewDir = this._lastViewDir ?? [0, 0, -1]
    const normal = rehomePlaneNormal(segDir, this._prevSegmentDir, viewDir)
    // `normal` is always a genuine unit vector (`rehomePlaneNormal` is
    // total), so `facePlaneBasis` never actually returns null here; the
    // fallback just keeps this function total without a non-null assertion.
    const { u, v } = facePlaneBasis(normal) ?? { u: [1, 0, 0] as V3, v: [0, 1, 0] as V3 }
    const plane: DrawPlane = { origin: anchor, normal, u, v, ground: isGroundPlane(anchor, normal) }
    return { plane, target: { kind: 'plane', plane, instance: this._activeInstance } }
  }

  /** Commit one segment anchor -> cursor, then chain forward from cursor. */
  private _commitPlaneSegment(plane: DrawPlane, target: SketchTarget, anchor: V3, cursor: V3): boolean {
    // Skip degenerate zero-length segments — one Euclidean check at
    // `DEGENERATE_SEGMENT_EPS` (the kernel's own `DegenerateSegment` line,
    // see the constant's doc) for ground and non-ground alike. This used to
    // be a per-axis legacy check at a hardcoded 1e-8 on ground and a
    // Euclidean 1e-8 elsewhere; both refused segments the kernel accepts,
    // and the inference engine's lock-projection disqualification (which
    // reads `tol::POINT_MERGE` directly) could therefore return a winner
    // this gate then refused — the nanometre-band remnant of the locked-
    // click degeneracy. The Euclidean form is the kernel's own predicate,
    // so the per-axis shape (whose stated purpose was bit-identical gating
    // at the OLD threshold) has nothing left to preserve.
    //
    // A refused click must never be SILENT (tool-parity playtest-2 defect: a
    // resolved snap that collapses back onto `anchor` — e.g. an inference
    // candidate for an axis the cursor never actually moved along — used to
    // discard the click with no toast, no error, and no visible feedback at
    // all, the worst failure mode for a drawing tool). `onToast` here is a
    // defensive backstop independent of WHY the click collapsed — an honest
    // "nothing to commit" beats silence — and mirrors `OffsetTool._commit`'s
    // identical guard/toast for the same reason. A click ON the last point
    // never gets here: it finishes the chain (`_isReclick`); a typed zero is
    // caught by `_commitTyped`.
    if (segmentLength(anchor, cursor) <= DEGENERATE_SEGMENT_EPS) {
      this.onToast(samePointMessage())
      return false
    }

    // Re-home (design §2b) instead of letting the kernel refuse: `cursor`
    // can legitimately leave the frozen `plane` two ways — a locked segment
    // direction aimed off it (the inference lock branch is deliberately not
    // plane-constrained — a directional inference, not a candidate snap),
    // or an off-plane POINT snap (`snapConstraint`'s `offPlanePoints`: a
    // chain that already re-homed must still snap back to, e.g., its own
    // origin vertex on an EARLIER sketch's plane — the 3d-line defect).
    // Predict that BEFORE committing, with the exact tolerance the kernel's
    // own PointOffPlane check uses (`isPointOnDrawPlane` mirrors
    // `kernel::tol::PLANE_DIST`), rather than committing speculatively and
    // catching the refusal. Unlocked, unsnapped cursors are already on
    // `plane` by construction (ray∩plane fallback), so this fires exactly
    // when the honoured target genuinely lies off the frozen plane.
    // Reachable from the GROUND plane too (`_planeCursor` lets a locked
    // cursor's z through instead of forcing it back to 0) — an up-arrow Z
    // lock from an ordinary ground anchor, the canonical case, re-homes
    // here exactly like a locked segment leaving any other frozen plane.
    // Chain bookkeeping as it stood BEFORE this segment — what a retype
    // restores so the re-commit sees exactly the state this click saw.
    const chainLenBefore = this._chainVertices.length
    const before = this.retype.mark()
    const prevDirBefore = this._prevSegmentDir
    const latchBefore = this._latchSnapshot()
    let armRetype = false
    let closesHeld = false

    let effectivePlane = plane
    let effectiveTarget = target
    // Restored if the re-homed segment is refused: the chain then stays on
    // its old plane and must keep continuing into its old detached sketch.
    let rehomedFromSketch: bigint | null | undefined
    const heldBeforeRehome = this._held
    if (!isPointOnDrawPlane(cursor, plane)) {
      const rehomed = this._rehomeChain(anchor, cursor)
      effectivePlane = rehomed.plane
      effectiveTarget = rehomed.target
      // A detached chain that re-homes onto a new plane starts a new
      // detached sketch there (a sketch lives on one plane).
      rehomedFromSketch = this.chainSketch
      this.chainSketch = null
      // Held segments lie on the plane being left: dropped (D6).
      this._held = []
    }

    try {
      // Detached (D12): latched at the chain's first segment. The first
      // segment opens a new detached sketch on the plane; the rest continue
      // into it as its own drafting context.
      const detached = this._latchChain()
      const liveSketch = detached ? this._liveChainSketch() : null
      const draftTarget = liveSketch !== null
        ? this._chainSketchTarget(liveSketch, effectiveTarget.instance)
        : draftTargetFromSketchTarget(effectiveTarget, detached, effectivePlane)
      // Each committed segment is its own draft — one Cmd+Z undoes exactly
      // that segment, matching LineTool's chain-forward-per-click semantics.
      // The draft's plane is the drafting context: the segment lowers into
      // face topology, an owned sketch, or a free sketch as the engine finds
      // it (loose lines on a face are fine). `regions_created` in the lifted
      // drawing is what says the chain closed a loop.
      const { result: closed, report } = runDraft(
        this.wasmScene,
        draftTarget,
        t({ context: 'tool', message: 'Line' }),
        (d) => addDraftSegment(this.wasmScene, d, anchor, cursor).length > 0,
      )
      this._noteChainSketch(report)
      const recorded = this.retype.mark().gen !== before.gen
      this._noteSegment(recorded, anchor, cursor)
      const planeTag = effectiveTarget.kind === 'existing'
        ? `sketch:${effectiveTarget.handle}`
        : `plane:${effectiveTarget.instance ?? 'world'}:${planeKey(effectiveTarget.plane)}`

      // Honest refusal instead of silent failure (tool-parity playtest-2
      // review finding B): region detection is strictly PER-PLANE — there is
      // no cross-plane vertex graph, matching the project's "no implicit
      // welding" invariant (docs/agents/ARCHITECTURE.md). A chain that
      // re-homed onto a NEW plane (`_rehomeChain`, §2b) and then visually
      // returns to a point that belongs to an EARLIER plane of this same
      // chain therefore creates a merely-coincident vertex THERE, not a weld
      // — `closed` comes back false with no region and no error, exactly
      // like any other still-open chain. Tell the user honestly rather than
      // silently accepting geometry that looks closed but isn't; an
      // ordinary "not closed yet" (no coincident earlier-plane point) is
      // unaffected and stays silent, as intended.
      // A face closed on another plane (`facesClosed`) or a solid formed
      // (`cells`) also means the loop closed (wireframe faces §4.2, §5).
      const loopClosed = closed || draftClosedLoop(report)
      if (!loopClosed) {
        // The last chain vertex is `anchor` and the one before it the other
        // end of the Line just drawn: a click back onto that one (an axis
        // lock still held, aimed at the start, lands on the Line's own foot)
        // retraces that Line, and two Lines make no loop.
        const spansEarlierPlane = this._chainVertices.slice(0, -2).some(
          (v) => v.plane !== planeTag && segmentLength(v.point, cursor) < CHAIN_VERTEX_MERGE_EPS,
        )
        if (spansEarlierPlane) {
          this.onToast(
            t`These lines do not lie on one plane, so no face formed.`,
          )
        }
      }
      if (this._chainVertices.length === 0) this._chainVertices.push({ point: anchor, plane: planeTag })
      this._chainVertices.push({ point: cursor, plane: planeTag })

      refreshAfterDraft(report, {
        onToast: (m) => this.onToast(m),
        onObject: (o) => this.onFaceImprint(o),
        onSketch: (sketch) => this.onCommit(sketch),
      })

      if (loopClosed) {
        // The loop closed into a face — end the chain (idle, ready for a new line).
        this.planeStage = { kind: 'idle' }
        this._snapProjected = false
        this.typed = ''
        this._lastPlaneCursor = null
        this._prevSegmentDir = null
        this._chainVertices = []
        this._dropHeld()
        this._resetChainLatch()
        this.lockAxis = null
        this.lockDir = null
        this.shiftAxisLock = false
        this._clearPreview()
        this.onMeasurementCb('')
        this.wasmScene.clear_transient_segments()
      } else {
        // Chain forward: the new point becomes the anchor for the next
        // segment, on the (possibly just re-homed) frozen plane/target.
        this.planeStage = { kind: 'anchored', plane: effectivePlane, target: effectiveTarget, anchor: cursor }
        this._prevSegmentDir = directionBetween(anchor, cursor)
        this._releaseArrowLock()
        this._lastPlaneCursor = null
        this.typed = ''
        this._clearPreview()
        this.onMeasurementCb('')
        this._publishTransient()
        armRetype = true
        // Held segments that run back onto the chain's first point end the
        // chain: no region forms to end it (D6).
        closesHeld = !this._chainRecorded && this._held.length >= 3 &&
          segmentLength(this._held[0].a, cursor) <= DEGENERATE_SEGMENT_EPS
      }
      // Arm only AFTER the draft ended: `draft_end` is what records the undo
      // step and moves the history generation, so a stamp taken before it
      // would already be stale.
      if (armRetype && !this._retyping) {
        const spec: RetypeSpec = {
          mode: 'plane', plane, target, anchor, endpoint: cursor,
          chainLen: chainLenBefore, prevSegmentDir: prevDirBefore,
          ...latchBefore, segDetached: this.chainDetached === true,
        }
        // A segment that recorded nothing opens the window with no entries.
        if (recorded) this.retype.armRecorded(spec, before)
        else this.retype.armHeld({ ...spec, held: true })
        this._retypeRayDir = this._lastRayDir
        this._retypeScreen = this._lastScreen
      }
      if (closesHeld) this._endChain()
      return true
    } catch (err) {
      // A refused FIRST segment starts no chain: the next click latches anew.
      if (latchBefore.chainDetachedBefore === null) {
        this.chainDetached = null
        this.chainForced = false
      }
      if (rehomedFromSketch !== undefined) {
        this.chainSketch = rehomedFromSketch
        this._held = heldBeforeRehome
      }
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      const message = kernelErrorMessage(code ?? 'Unknown', rawMsg)
      this.onToast(message, code ?? undefined)
      return false
    }
  }

  // ------------------------------------------------------------------ face mode

  private _onPointerDownFace(snap: Snap | null, ray: Ray): void {
    if (this.faceStage.kind === 'idle') {
      if (snap === null) return

      const eligible = this._facePickAt(snap, ray)
      if (eligible === null) return

      const { object: objectHandle, face: faceHandle, normal } = eligible
      // On the face's plane: a hidden point that is no part of the face
      // (X-ray) drops onto it, disclosed, like the later clicks.
      const first = firstPointOnFace(this.wasmScene, eligible, this._activeInstance, snap, ray)
      const anchor: V3 = first.point
      this._snapProjected = first.projected

      this.faceStage = {
        kind: 'anchored',
        object: objectHandle,
        face: faceHandle,
        normal,
        planePoint: anchor,
        points: [anchor],
      }
      this._lastFaceCursor = null
      this.typed = ''
      this.onMeasurementCb('')
      this._publishTransient()
    } else {
      const cursor = this._faceCursor(snap, ray)
      if (cursor === null) return
      const last = this.faceStage.points[this.faceStage.points.length - 1]
      // End-on lock, nothing hovered: the click does nothing (see plane mode).
      if (this._judgeEndOn(snap, ray, last, cursor)) {
        this.endOn.show(this.preview, last)
        return
      }
      const end = this._displayedEnd(last, cursor, this._faceReferenceSnap ?? snap, this.faceStage.points)
      if (this._isReclick(end, last, ray, snap)) {
        this._finishOnReclick()
        return
      }
      // Blocked before the click: it does nothing.
      if (this._leavesFace(end)) return
      this._appendFacePoint(end)
    }
  }

  /**
   * Append a point to the face-mode path, skipping a degenerate (zero-length)
   * segment.
   *
   * A refused click must never be SILENT (tool-parity playtest-2 defect —
   * see `_commitPlaneSegment`'s identical guard/toast) and delta-review
   * finding 2: this face-mode guard had the same collapse-to-the-last-point
   * failure mode as the plane-mode one but, unlike it, discarded the click
   * with no toast at all. `onToast` here is the same defensive backstop for
   * the same reason — an honest "nothing to commit" beats silence. A click
   * ON the last point never gets here: it finishes the chain (`_isReclick`).
   */
  private _appendFacePoint(point: V3): boolean {
    if (this.faceStage.kind !== 'anchored') return false
    const { points, object, face } = this.faceStage
    const last = points[points.length - 1]
    if (segmentLength(last, point) <= DEGENERATE_SEGMENT_EPS) {
      this.onToast(samePointMessage())
      return false
    }

    // A locked first segment that leaves the face, where no face holding the
    // lock was in view to move onto (`_readoptFaceForLock`): the anchor is a
    // point like any other, and the chain leaves the face as a plane chain's
    // locked segment leaves its plane (`_commitPlaneSegment` re-homes it).
    // Inside an entered Object drawing stays on its faces, and the kernel's
    // refusal says so.
    if (points.length === 1 && this._activeContext === null && !this._onFacePlane(point)) {
      return this._leaveFaceForPlane(point)
    }

    // Each click is its own draft on the face (one undo step), exactly like
    // a ground chain: the segment lowers into face topology, the object's
    // owned sketch, or — over no face — a free sketch. Nothing is waiting to
    // "reach an edge"; a refusal leaves the chain as it was.
    const latchBefore = this._latchSnapshot()
    const before = this.retype.mark()
    if (!this._commitFaceSegment(object, face, last, point)) return false

    points.push(point)
    this._releaseArrowLock()
    this._lastFaceCursor = null
    this.typed = ''
    this._clearPreview()
    this.onMeasurementCb('')
    // Clicking back onto the chain's own start closes a loop: the chain is
    // done, exactly as a ground chain closing a region ends itself. The
    // `dblclick` a double-click on that start point then delivers belongs
    // to this chain too (`onDoubleClick` consumes it) — not to the
    // Viewport's enter-a-group gesture.
    if (points.length >= 4 && segmentLength(points[0], point) <= DEGENERATE_SEGMENT_EPS) {
      this._closedByClick = true
      this._endChain()
      return true
    }
    this._publishTransient()
    if (!this._retyping) {
      const spec: RetypeSpec = {
        mode: 'face', object, face, anchor: last, endpoint: point, index: points.length - 1,
        ...latchBefore, segDetached: this.chainDetached === true,
      }
      if (this._lastSegHeld) this.retype.armHeld({ ...spec, held: true })
      else this.retype.armRecorded(spec, before)
      this._retypeRayDir = this._lastRayDir
      this._retypeScreen = this._lastScreen
    }
    return true
  }

  /** Whether `point` lies on the anchored face chain's plane (the kernel's
   *  plane tolerance, as `isPointOnDrawPlane`). */
  private _onFacePlane(point: V3): boolean {
    if (this.faceStage.kind !== 'anchored') return false
    const { planePoint, normal } = this.faceStage
    const basis = facePlaneBasis(normal) ?? { u: [1, 0, 0] as V3, v: [0, 1, 0] as V3 }
    return isPointOnDrawPlane(point, { origin: planePoint, normal, u: basis.u, v: basis.v, ground: false })
  }

  /**
   * The bare-anchor face chain becomes a plane chain on the face's plane
   * through its anchor, and commits `point` there: off that plane, so
   * `_commitPlaneSegment` re-homes the chain onto a plane holding the
   * segment, exactly as the same locked segment from a point on the ground
   * would. If that commit is refused (it says so) the chain is put back on
   * the face as it was.
   */
  private _leaveFaceForPlane(point: V3): boolean {
    if (this.faceStage.kind !== 'anchored') return false
    const face = this.faceStage
    const anchor = face.points[0]
    const basis = facePlaneBasis(face.normal)
    if (basis === null) return false
    const plane: DrawPlane = {
      origin: anchor, normal: face.normal, u: basis.u, v: basis.v,
      ground: isGroundPlane(anchor, face.normal),
    }
    const target: SketchTarget = { kind: 'plane', plane, instance: this._activeInstance }
    const lastFaceCursor = this._lastFaceCursor
    this.faceStage = { kind: 'idle' }
    this._lastFaceCursor = null
    this.planeStage = { kind: 'anchored', plane, target, anchor }
    this._prevSegmentDir = null
    this._chainVertices = []
    this._lastPlaneCursor = null
    if (this._commitPlaneSegment(plane, target, anchor, point)) return true
    this.planeStage = { kind: 'idle' }
    this.faceStage = face
    this._lastFaceCursor = lastFaceCursor
    return false
  }

  /** Commit one face-chain segment `a` → `b` as a draft on `face`. Once an
   *  earlier segment has split or rewritten the face, its handle may be
   *  gone: the draft then opens on the face's PLANE instead (the plane is
   *  the drafting context, and it lifts the same drawing). */
  private _commitFaceSegment(object: bigint, face: bigint, a: V3, b: V3): boolean {
    const run = (target: DraftTarget) =>
      runDraft(this.wasmScene, target, t({ context: 'tool', message: 'Line' }), (d) => addDraftSegment(this.wasmScene, d, a, b))
    const wasUnlatched = this.chainDetached === null
    const genBeforeRun = this.retype.mark().gen
    try {
      // Detached (D12): the first segment opens a new detached sketch on the
      // face's plane; the rest continue into it. A detached commit changes no
      // object, so `onFaceImprint` is never called for it.
      const detached = this._latchChain(faceDrawsDetached(this.wasmScene, object))
      const liveSketch = detached ? this._liveChainSketch() : null
      let outcome: ReturnType<typeof run>
      try {
        outcome = run(
          liveSketch !== null
            ? this._chainSketchTarget(liveSketch, this._activeInstance)
            : { kind: 'face', object, face, instance: this._activeInstance, ...(detached ? { detached: true as const } : {}) },
        )
      } catch (err) {
        const code = parseKernelErrorCode(err)
        if (code !== 'UnknownFace' || this.faceStage.kind !== 'anchored') throw err
        const { planePoint, normal } = this.faceStage
        const basis = facePlaneBasis(normal)
        if (basis === null) throw err
        outcome = run({
          kind: 'plane',
          plane: {
            origin: planePoint, normal, u: basis.u, v: basis.v,
            ground: isGroundPlane(planePoint, normal),
          },
          instance: this._activeInstance,
          ...(detached ? { detached: true as const } : {}),
        })
      }
      this._noteChainSketch(outcome.report)
      this._noteSegment(this.retype.mark().gen !== genBeforeRun, a, b)
      refreshAfterDraft(outcome.report, {
        onToast: (m) => this.onToast(m),
        onObject: (o) => this.onFaceImprint(o),
        onSketch: (sketch) => this.onCommit(sketch),
      })
      return true
    } catch (err) {
      if (wasUnlatched) {
        this.chainDetached = null
        this.chainForced = false
      }
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      const message = kernelErrorMessage(code ?? 'Unknown', rawMsg)
      this.onToast(message, code ?? undefined)
      return false
    }
  }

  /**
   * Resize the segment just placed to `distance` along its own direction
   * (module doc — `RetypeSpec`). Plane mode: the shared undo/re-commit cycle
   * with the chain bookkeeping restored around it. Face mode: move the last
   * appended point — nothing has reached the kernel yet.
   */
  private _retypeLast(distance: number, typedText: string): void {
    const spec = this.retype.spec
    if (spec === null) return
    // A signed length flips the segment to the other side of its start, as
    // a typed NEW segment does (`_commitTyped` → `pointAlong`); only a
    // near-zero length is refused — and never silently (this file's rule:
    // an honest "nothing to commit" beats silence, see `_commitPlaneSegment`).
    if (Math.abs(distance) <= DEGENERATE_SEGMENT_EPS) {
      this.onToast(zeroLengthMessage())
      this.typed = ''
      this.onMeasurementCb('')
      return
    }
    const dir = directionBetween(spec.anchor, spec.endpoint)
    if (dir === null) return
    const newEnd = pointAlong(spec.anchor, dir, distance)
    const outcome = this.retype.apply(
      (hot) => this._relaySegment(hot, newEnd),
      (hot) => this._relaySegment(hot, hot.endpoint),
      (hot) => ({ ...hot, endpoint: newEnd, held: this._lastSegHeld }),
    )
    if (outcome === 'stale') {
      // Found too late: the window is over and the text goes back (D41).
      let shown: string | null = null
      for (const ch of typedText) shown = this.retype.endedKey(ch)
      this._showEnded(shown)
    }
  }

  /** Re-lay the hot segment to `end` through the ordinary commit path, with
   *  the chain bookkeeping first put back to what it was before that
   *  segment (its own commit will advance it again). */
  private _relaySegment(hot: RetypeSpec, end: V3): boolean {
    this._retyping = true
    try {
      const detachedNow = this.chainDetached
      const sketchNow = this.chainSketch
      // Put the chain's Detached latch back to what the segment saw: the
      // retracted first segment of a detached chain took its sketch with it.
      this.chainDetached = hot.chainDetachedBefore ?? hot.segDetached
      this.chainSketch = hot.chainSketchBefore
      // The chain's held segments and recorded mark go back to what they
      // were before the segment (D6); a refused commit puts them back as
      // they are now, since the segment then stays as it was.
      const heldNow = this._held
      const recordedNow = this._chainRecorded
      const lastHeldNow = this._lastSegHeld
      this._held = this._busyTainted ? [] : [...hot.heldBefore]
      this._chainRecorded = this._busyTainted ? true : hot.recordedBefore
      // The chain as it stands: a refused commit leaves the segment in place,
      // so the chain must go on from its end, not from its start.
      const planeNow = this.planeStage
      const faceNow = this.faceStage.kind === 'anchored'
        ? { ...this.faceStage, points: [...this.faceStage.points] }
        : this.faceStage
      const verticesNow = [...this._chainVertices]
      const prevDirNow = this._prevSegmentDir
      let ok: boolean
      if (hot.mode === 'face') {
        if (this.faceStage.kind !== 'anchored') {
          ok = false
        } else {
          this.faceStage.points.length = hot.index
          this.faceStage.object = hot.object
          this.faceStage.face = hot.face
          this.typed = ''
          this.onMeasurementCb('')
          ok = this._appendFacePoint(end)
        }
      } else {
        this.planeStage = { kind: 'anchored', plane: hot.plane, target: hot.target, anchor: hot.anchor }
        this._chainVertices.length = hot.chainLen
        this._prevSegmentDir = hot.prevSegmentDir
        this.typed = ''
        this.onMeasurementCb('')
        ok = this._commitPlaneSegment(hot.plane, hot.target, hot.anchor, end)
      }
      if (!ok) {
        this._held = heldNow
        this._chainRecorded = recordedNow
        this._lastSegHeld = lastHeldNow
        this.planeStage = planeNow
        this.faceStage = faceNow
        this._chainVertices = verticesNow
        this._prevSegmentDir = prevDirNow
        this.chainDetached = detachedNow
        this.chainSketch = sketchNow
      }
      return ok
    } finally {
      this._retyping = false
    }
  }

  /** Quietly close the retype window — the host calls this before an
   *  explicit undo/redo/delete (`disarmActivePostCommitWindow`). */
  disarmRetype(): void {
    this.retype.close()
    this._dropEnded()
    this._dropDragDone()
  }

  /** The host disarms (Undo, Redo, delete): the window ends, and typed keys
   *  after it show blocked (D38). A chain still being drawn keeps going. */
  endRetype(): void {
    if (!this.retype.isOpen) return
    this.retype.end()
    this.typed = ''
    this.onMeasurementCb('')
  }

  /** A plugin hold blanks the measurement box: the text it showed goes too,
   *  so a later key cannot extend a value no one can see. The resize window
   *  stays as it was. */
  dropIdleEntry(): void {
    if (this.gestureInFlight()) return
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- key name, not copy
    if (this._endedText !== '') while (this.retype.endedKey('Backspace') !== null) { /* drain */ }
    this.typed = ''
    this._endedText = ''
  }

  /** The document changed: a window another write made stale ends now, with
   *  no key needed, and its measurement clears (D37 b). */
  onDocumentChanged(): void {
    if (!this.retype.check()) return
    this.typed = ''
    this._endedText = ''
    this.onMeasurementCb('')
  }

  /** Key-time staleness (D37 a). A value half typed in the open window moves
   *  into the ended buffer, so the keys already typed are not lost. */
  private _checkRetype(): void {
    if (!this.retype.check()) return
    const carried = this.typed
    this.typed = ''
    let shown: string | null = null
    for (const ch of carried) shown = this.retype.endedKey(ch)
    this._showEnded(shown)
  }

  /** Show the ended buffer, in the error color; null hides the box. */
  private _showEnded(text: string | null): void {
    this._endedText = text ?? ''
    if (text === null) {
      this.onMeasurementCb('')
      return
    }
    const blocked: BlockedEntry = { code: 'RetypeEnded', reason: t`Line already finished. Click to start again.` }
    this.onMeasurementRaw(this.sep.decorate(typedLengthReadout(text)), { blocked })
  }

  /** Drop the ended buffer and its box (Escape, a press, a tool switch). */
  private _dropEnded(): void {
    if (this._endedText === '') return
    this._endedText = ''
    this.onMeasurementCb('')
  }

  // ------------------------------------------------------------------ preview

  /**
   * Emit a LineSegments preview for a single segment. Endpoints are used
   * exactly as given — the preview's depth bias (PREVIEW_LINE_STYLE,
   * depthPolicy.ts) settles coincidence with the ground/committed lines, so
   * no z-lift.
   */
  private _drawRubberBandSegment(a: V3, b: V3, style: FatSegmentsOpts): void {
    const pts = new Float32Array([...a, ...b])
    this.preview.add(makeFatSegments(pts, style))
  }

  /**
   * The rubber band's colour/weight for the CURRENT resolved `snap`
   * (tool-parity playtest2 §2c — "the line turns green [...] and locks in
   * on that axis"). `snap.direction` is set exactly when the kernel's
   * result is axis-relevant: the kernel's OWN soft-axis inference (no lock
   * held — `SnapKind::OnAxis`, generated through the anchor per
   * `inference::resolve`'s docs) OR an active `lockAxis` hold (which
   * attaches its direction to whatever the lock resolved to, `OnAxis` or a
   * point candidate riding the locked line alike). Either way, painting the
   * whole segment in that axis's colour is the visual Kurt asked for.
   *
   * Hard (`this.lockAxis !== null`) reads BOLDER than soft — SketchUp's own
   * convention for an explicit hold, and the one thing this preview must do
   * to keep the two readable apart (see `HARD_LOCK_PREVIEW_WIDTH_PX`'s doc).
   * Falls back to the plain `PREVIEW_LINE_STYLE` (blue) whenever there's no
   * direction to paint, or it doesn't read as one of the three frame axes.
   */
  private _previewStyle(snap: Snap | null, joinsFace: boolean): FatSegmentsOpts {
    // A chain in progress is drawn with the mode latched at its first
    // segment (a mid-chain tap only applies to the next chain).
    const base = this.sep.previewStyle(joinsFace, this.chainDetached ?? this.sep.on)
    if (snap === null || snap.direction === undefined) return base
    const match = axisColorForDirection(
      snap.direction,
      LINE_AXIS_PREVIEW_TOL_DOT,
      axisColorsForTheme(getResolvedTheme()),
      getDrawingAxes(this.wasmScene),
    )
    if (match === null) return base
    return {
      ...base,
      color: match.color,
      widthPx: this._locked() ? HARD_LOCK_PREVIEW_WIDTH_PX : PREVIEW_LINE_STYLE.widthPx,
    }
  }

  private _clearPreview(): void {
    this.endOn.hide(this.preview)
    this.preview.traverse((child) => {
      disposeFatSegments(child)
      if (child instanceof THREE.LineSegments) {
        child.geometry.dispose()
        if (child.material instanceof THREE.Material) {
          child.material.dispose()
        }
      }
    })
    this.preview.clear()
  }
}
