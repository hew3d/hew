/**
 * RectangleTool — two-click rectangle sketching.
 *
 * Typed dimensions work at two moments: after the FIRST click (the classic
 * VCB — `W,D` + Enter commits the rectangle at that size) and after the
 * SECOND click (the retype window — `W,D` + Enter RESIZES the rectangle just
 * committed, in place, as often as wanted, until the next click, Escape,
 * tool switch, or any other change to the document; see `RetypeHot`). The
 * second is SketchUp's idiom of "draw roughly, then type the size".
 *
 * Two modes:
 *
 * Plane mode (activeContext === null, no eligible face): the drawing plane
 * is resolved once, at the first click, and frozen for the rest of the
 * gesture (sketches on any plane — design doc §1/§4):
 *   - A top-level hover over a committed sketch whose plane is non-ground
 *     (`pick_sketch` + `planeFromSketch`) adopts THAT sketch's plane —
 *     SKETCH MODE — and the rectangle's four segments land in that one
 *     sketch (`SketchTarget.existing`).
 *   - Otherwise the plane is the ground plane — PLANE MODE, today's
 *     behavior — segments land in the shared per-plane cached sketch
 *     (`SketchTarget.plane`; `begin_ground_sketch()` on a cache miss).
 *   On the ground plane, with the drawing axes not turned, every corner is
 *   computed by the EXACT legacy `rectangleCorners` (z = 0, no basis math) —
 *   bit-identical committed coordinates. With turned drawing axes the sides
 *   of a horizontal plane's rectangle follow red and green. On any other
 *   plane, corners come from `faceRectangleCorners`
 *   (the same helper face mode uses), and the cursor is the snap (already
 *   plane-constrained via `snapConstraint`) or, absent one, ray∩plane.
 *
 *   1. First click: anchor corner
 *   2. Move: rubber-band rectangle preview on the plane
 *   3. Second click: commit — four `draft_add_segment` calls forming the
 *      rectangle, in one `runDraft`
 *   4. Esc between clicks: cancel stage 1
 *   Calls onCommit() after each successful commit so the viewport can
 *   refresh scene geometry and trigger re-render.
 *
 * Face mode (an eligible Object face is under the cursor — decided per
 * pointer event like LineTool, not by whether an editing context is active;
 * see `faceDraw.ts` for the shared plain-object eligibility policy):
 *   1. First click on an eligible face: anchor corner (on face plane)
 *   2. Move: rubber-band rectangle preview projected onto that face plane
 *   3. Second click: commit — one `runDraft` on that face
 *   4. Esc: cancel
 *   Calls onFaceImprint(objectId) after each successful imprint so the viewport
 *   can refresh the scene.
 */

import { t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { Tool, Snap, SnapConstraint, EditContext, OnMeasurement, BlockedEntry } from './types'
import { editContextEq } from './types'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import type { V3 } from '../viewport/geoHelpers'
import { rectangleCorners, faceRectangleCorners, facePlaneBasis, rectangleDimensionAxes, defaultGrowthSigns } from '../viewport/geoHelpers'
import { parseKernelErrorCode, kernelErrorMessage } from '../kernelErrors'
import { makeFatSegments, disposeFatSegments } from '../viewport/fatLine'
import { formatLength, getLengthUnit, parseDimensionsToMeters, parseTypedLength } from '../settings/units'
import { effectiveDecimalMark } from '../settings/decimalMark'
import { splitEntry } from './entrySplit'
import { editDimsBuffer, nextIdlePlaneLock, axisLockColorName, arrowToAxis } from './moveInput'
import { extendsEntry, isEntryKey, notPositive, typeDims, noteTypedAttempt, openEntryClass, typedEntryBlocked, type EntryClass, typedPairReadout } from './typedEntry'
import type { SketchTarget } from './sketchGesture'
import { DetachedMode, type OnDetachedChange } from './detachedMode'
import { runDraft, addDraftLoop, refreshAfterDraft, refreshAfterUndone, draftTargetFromSketchTarget, faceDrawsDetached } from './draftCommit'
import { cameraView } from './viewPlaneInference'
import { namedPointLeavesPlane, isNamedPointSnap, drawPlaneThrough, isGroundPlane, SketchPickCache, resolveIdleDrawTarget, resolveClickDrawTarget, nextGestureLockPlane, groundNaturalTarget, DrawPlaneTracker, pinnedPlaneThrough, faceStageDrawPlane, idleFallbackPlane, customPipPlaneFor, pinCustomPlane, type DrawPlane, type DrawPlaneState, type IdleDrawTarget, type IdleHoverResolution, type CameraView } from './drawPlane'
import { getDrawingAxes } from './drawingAxes'
import { ReferenceLines, drawingFrame, resolveDrawCursor, resolveIdleReference, faceEdgeSnap, edgeUsableOn, type DrawCursor } from './referenceLines'
import { ineligibleFacePlane, FacePickCache, defaultFaceEligible, worldFaceNormal, worldFacePlane, snapOnObjectBoundary, type FaceEligible, type FaceThroughPick, cursorOnFrozenPlane, firstPointOnFace } from './faceDraw'
import { pickRenderMode } from './pickPolicy'
import { displayedLength, isFreePick } from './displayedValue'
import { RetypeWindow, idleRetypeCapturesKey, isTypedEntryKey, type RetypeMark } from './retypeWindow'
import { PlanePin } from './planePin'
import { heldFaceStands, heldPlaneStands, withoutStaleSketch } from './gestureAnchor'
import type { ReferenceEdge, ReferenceEdgeGesture } from './referenceEdge'
import { ShiftHold } from './shiftHold'

/** Smallest side, in metres, a ground rectangle may commit with. See the
 *  degeneracy check in `onPointerDown` for why this is per-axis and why it
 *  sits deliberately above the kernel's `tol::POINT_MERGE`. */
export const RECTANGLE_MIN_SIDE = 1e-8

/** A cursor within this distance (meters) of the anchor along an axis has no
 *  heading on it — sub-micron wobble from a snapped click must not pick a side. */
const HEADING_EPSILON = 1e-6

/** Signed extents of `cursor − anchor` along a plane's two dimension axes
 *  (`rectangleDimensionAxes`): W's axis first, D's second. */
function projectOntoAxes(anchor: V3, cursor: V3, axes: { first: V3; second: V3 }): [number, number] {
  const dx = cursor[0] - anchor[0]
  const dy = cursor[1] - anchor[1]
  const dz = cursor[2] - anchor[2]
  const { first, second } = axes
  return [
    dx * first[0] + dy * first[1] + dz * first[2],
    dx * second[0] + dy * second[1] + dz * second[2],
  ]
}

export type RectangleCommitResult = {
  sketchHandle: bigint
  /** Handles of regions created by the last segment (may be empty if not yet closed) */
  regionsCreated: bigint[]
}

export type OnRectangleCommit = (result: RectangleCommitResult) => void
export type OnFaceImprint = (objectId: bigint) => void
export type OnToast = (message: string, code?: string) => void

/** Plane stage: waiting for first click, or waiting for second click, on a
 *  frozen `DrawPlane`/`SketchTarget`. `natural` (design §2a) is the plane/
 *  target this gesture would have anchored onto at its own first click had
 *  no idle lock been active — what a mid-gesture arrow-key lock reverts to
 *  when toggled back off (see `nextGestureLockPlane` in drawPlane.ts). */
type PlaneStage =
  | { kind: 'idle' }
  | {
      kind: 'anchored'
      plane: DrawPlane
      target: SketchTarget
      anchor: V3
      natural: { plane: DrawPlane; target: SketchTarget }
      /** Set when an arrow lock moved a FACE-anchored gesture onto this
       *  plane (GitHub #51): releasing the lock goes back to that face
       *  instead of to `natural`. */
      fromFace?: AnchoredFaceStage
    }

/** Face stage: idle, or anchored on a specific face plane */
type AnchoredFaceStage = {
  kind: 'anchored'
  object: bigint
  face: bigint
  normal: V3
  /** A world-space point that lies on the face plane (the first click position) */
  planePoint: V3
  anchor: V3
}
type FaceStage = { kind: 'idle' } | AnchoredFaceStage

/**
 * The just-committed rectangle, kept in a `RetypeWindow` so typed
 * dimensions can resize it after the fact — SketchUp's idiom: click both
 * corners, then type `W,D` + Enter and the rectangle redraws to those
 * dimensions, as often as you like, until the next action. `anchor` and
 * `far` are the two corners the commit used (`far` fixes which way each
 * dimension grows). The undo/re-commit cycle and its history-generation
 * guard live in retypeWindow.ts.
 */
type RetypeSpec = {
  anchor: V3
  far: V3
  /** Detached mode the rectangle was drawn with — a retyped size re-commits
   *  with the same mode (separate-shapes design §6.1). */
  detached: boolean
} & (
  | { mode: 'plane'; plane: DrawPlane; target: SketchTarget }
  | { mode: 'face'; object: bigint; face: bigint; normal: V3 }
)

/** The keys the idle retype buffer can accept, once it holds something —
 *  the same character set the anchored-stage VCB feeds `editDimsBuffer`. */
function isDimsBufferKey(key: string): boolean {
  return (
    (key >= '0' && key <= '9') ||
    key === '.' ||
    key === ',' ||
    key === 'x' ||
    key === 'X' ||
    key === ' ' ||
    key === 'Backspace' ||
    key === "'" ||
    key === '"' ||
    key === '/' ||
    key === '-' ||
    /^[mckftinMCKFTIN]$/.test(key)
  )
}

export class RectangleTool implements Tool {
  /** Idle over empty space, the plane follows the view (`Tool.followsViewPlane`). */
  readonly followsViewPlane = true
  readonly name = 'Rectangle'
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
    const idle = this.planeStage.kind === 'idle' && this.faceStage.kind === 'idle' && !this.retype.isOpen
    return this.sep.hint(this._stageHint(), idle)
  }

  private _stageHint(): string {
    if (!this.capturingInput() && this.idlePlaneLock === null && this.pin.current === null && this.retype.isOpen) {
      return t`Type exact dimensions to resize the rectangle you just drew — or click the first corner of the next one.`
    }
    if (this.planeStage.kind !== 'idle' || this.faceStage.kind !== 'idle') {
      return t`Click the opposite corner — or type exact dimensions.`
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
      return t`Facing the ${axis} plane — click the first corner to draw on it; ↑ for the ground, Shift pins it.`
    }
    return t`Click the first corner — on the ground plane or any face or sketch.`
  }

  private planeStage: PlaneStage = { kind: 'idle' }
  private faceStage: FaceStage = { kind: 'idle' }
  private preview: THREE.Group
  private wasmScene: WasmScene
  private onCommit: OnRectangleCommit
  private onFaceImprint: OnFaceImprint
  private onToast: OnToast
  private onMeasurementCb: OnMeasurement
  /** Detached mode (Ctrl/Cmd tap): the next rectangle joins nothing. */
  private readonly sep: DetachedMode

  /** The current editing context (component-edit-parity.md phase A1) — see
   *  LineTool's identical fields for the full rationale. */
  private _editContext: EditContext = { kind: 'top' }

  /** The entered OBJECT id, or null — unchanged meaning from the old
   *  `_activeContext` field. */
  private get _activeContext(): bigint | null {
    return this._editContext.kind === 'object' ? this._editContext.id : null
  }

  /** The entered component INSTANCE id, or null (component-edit-parity.md
   *  phase A2). */
  private get _activeInstance(): bigint | null {
    return this._editContext.kind === 'instance' ? this._editContext.id : null
  }

  /** VCB buffer — raw string being typed by the user (W,D in display units) */
  private typed: string = ''

  /** The just-committed rectangle, resizable by typed dimensions until the
   *  next pointer action, Escape, tool switch, or any other document
   *  mutation (see `RetypeSpec` and retypeWindow.ts). */
  private readonly retype: RetypeWindow<RetypeSpec>
  /** The retype buffer — `W,D` being typed while IDLE with the window open.
   *  Separate from `typed` (the anchored-stage buffer) so the two windows
   *  can never bleed into each other. */
  private retypeTyped: string = ''
  /** The text of the ended window's buffer, as last shown (the buffer itself
   *  lives in `retype`). Non-empty only in the ended state (D39). */
  private _endedText = ''
  /** The caller's readout, undecorated: the ended box carries a `blocked`
   *  reason, which `DetachedMode.report` does not pass on. */
  private readonly onMeasurementRaw: OnMeasurement

  /** Last rubber-band cursor positions, tracked for typed-entry sign/direction */
  private _lastPlaneCursor: V3 | null = null
  private _lastFaceCursor: V3 | null = null
  /** The snap `_faceCursor` put in place of the engine's for the last cursor
   *  (a line along or square to the reference edge), or null. */
  private _faceReferenceSnap: Snap | null = null

  /** Idle plane lock (design §5.2): while FULLY idle (no anchored stage),
   *  an arrow key locks the future plane's NORMAL to a world axis (0=X/red,
   *  1=Y/green, 2=Z/blue — `arrowToAxis`); the same arrow again, or
   *  Escape/ArrowDown, clears it. An ACTIVE lock overrides face pick and
   *  sketch-hover adoption on the next click (SketchUp: an explicit lock
   *  beats inference) — see `_currentMode`/`_resolveClickTarget`. Survives a
   *  completed gesture (cleared only by `cancel()`, which
   *  `onDocumentReset()`/`setEditContext()` already route through). */
  private idlePlaneLock: 0 | 1 | 2 | null = null

  /** Shift-pinned drawing plane (GitHub issue 14) — see planePin.ts. Idle
   *  hovers feed it the plane the next click would land on; a Shift press
   *  pins that plane for the whole gesture (and the next, until released).
   *  Mutually exclusive with `idlePlaneLock`: whichever is set last wins. */
  private readonly pin = new PlanePin()

  /** The last hover point seen while idle-locked (design §6 bullet 1) — feeds
   *  `drawPlaneState()`'s locked plane. Reset to null whenever the
   *  lock itself changes (a fresh lock has no hover yet) and by `cancel()`. */
  private _lastIdleHoverPoint: V3 | null = null

  /** The camera's forward direction and eye, refreshed every frame via
   *  `updateCamera` (view-plane inference: the idle picker infers the axis
   *  plane that faces the camera from it). `null` until the first frame, so a
   *  caller that never feeds a camera keeps the ground fallback. */
  private _view: CameraView | null = null
  /** `_view` as it stood at the gesture's first press, so a mid-gesture
   *  arrow release reverts to the plane an unlocked first click would have
   *  chosen even if the camera has orbited since. */
  private _gestureView: CameraView | null = null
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

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    onCommit: OnRectangleCommit,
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
    // A comma separates the two sides here, so it never opens an entry.
    this.retype = new RetypeWindow(wasmScene, { opener: (k) => k !== ',' && isTypedEntryKey(k), buffer: isDimsBufferKey }, false, (touched) => {
      refreshAfterUndone(touched, {
        onObject: (o) => this.onFaceImprint(o),
        onSketch: (sketch) => this.onCommit({ sketchHandle: sketch, regionsCreated: [] }),
      })
    })
  }

  /** The single editing-context channel (component-edit-parity.md phase A1;
   *  replaces `setActiveContext`). */
  setEditContext(ctx: EditContext): void {
    if (editContextEq(ctx, this._editContext)) return
    this._editContext = ctx
    this.cancel()
  }

  /** Per-pointer-event `pick_face` memo — see `FacePickCache` in faceDraw.ts. */
  private readonly _pickCache = new FacePickCache()
  /** Per-pointer-event `pick_sketch` memo — see `SketchPickCache` in drawPlane.ts. */
  private readonly _sketchPickCache = new SketchPickCache()

  /** Optional richer eligibility, injected by the Viewport (which knows the
   *  full group/instance context path the tool can't see). Null = the shared
   *  default policy in faceDraw.ts. */
  private _faceEligible: FaceEligible | null = null
  setFaceEligibility(pred: FaceEligible | null): void {
    this._faceEligible = pred
  }

  /** Plain objects are directly drawable at the top level; inside an entered
   *  object context only that object's faces are — see faceDraw.ts. */
  private _isEligible(objectHandle: bigint, instanceHandle: bigint | undefined): boolean {
    if (this._faceEligible !== null) return this._faceEligible(objectHandle, instanceHandle)
    return defaultFaceEligible(this.wasmScene, this._activeContext, objectHandle, instanceHandle)
  }

  /** The eligible face under `ray`, or null (memoized per pointer event). */
  private _eligiblePickFor(ray: Ray): { object: bigint; face: bigint } | null {
    return this._pickCache.pickFor(this.wasmScene, ray, (object, instance) =>
      this._isEligible(object, instance))
  }

  /**
   * The eligible face a click at `snap` means, with its world plane. For a
   * snap ON an object's edge or corner (`snapOnObjectBoundary`) the plain
   * pick under the ray is a coin toss between the faces meeting there — or a
   * miss, which used to send the whole gesture to the GROUND plane (a
   * Rectangle started on a vertical edge's midpoint landed at z = 0) — so
   * the ranked boundary pick (`FacePickCache.faceThrough`) answers instead:
   * the most camera-facing eligible face whose plane holds the snapped
   * point. Any other snap keeps the plain pick, with the plane read from it.
   */
  private _facePickAt(snap: Snap | null, ray: Ray): FaceThroughPick | null {
    if (snapOnObjectBoundary(snap)) {
      return this._pickCache.faceThrough(
        this.wasmScene, ray, (object, instance) => this._isEligible(object, instance),
        this._activeInstance, [[snap.x, snap.y, snap.z]],
      )
    }
    const eligible = this._eligiblePickFor(ray)
    if (eligible === null) return null
    const normal = worldFaceNormal(this.wasmScene, eligible.object, eligible.face, this._activeInstance)
    if (normal === null) return null
    return { ...eligible, normal, point: snap !== null ? [snap.x, snap.y, snap.z] : [0, 0, 0] }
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

  /** The cursor's position on `plane`. On the ground plane this is EXACTLY
   *  `[snap.x, snap.y, 0]` (no basis math, snap required) — the legacy fast
   *  path, bit-identical to before this module existed. On any other plane:
   *  the snap (already plane-constrained via `snapConstraint`) if present,
   *  else ray∩plane. */
  private _planeCursor(snap: Snap | null, ray: Ray, plane: DrawPlane): V3 | null {
    if (plane.ground) {
      if (snap === null) return null
      // The foot and the "projected" verdict come from the one place every
      // frozen plane gets them (`cursorOnFrozenPlane`); the committed
      // coordinates stay the exact legacy `[x, y, 0]`, so ground commits are
      // bit-identical (at world identity the foot of (x, y, z) is (x, y, 0)).
      this._snapProjected = cursorOnFrozenPlane(snap, ray, plane.origin, plane.normal)?.projected ?? false
      return [snap.x, snap.y, 0]
    }
    // A non-ground plane is frozen like a face: an off-plane snap (X-ray)
    // drops onto it, disclosed (`cursorOnFrozenPlane`).
    const at = cursorOnFrozenPlane(snap, ray, plane.origin, plane.normal)
    this._snapProjected = at?.projected ?? false
    return at?.point ?? null
  }

  /** Reference points and lines (design §3, `referenceLines.ts`). */
  private readonly refs = new ReferenceLines()

  /** The snap the cue should draw for the last plane-mode move: a reference
   *  line's (kind `from-point`, with its foot and tie) or a projected snap's
   *  (tie line), else the engine's own; null when there is nothing to
   *  override (`Viewport.toolSnapForCues`). */
  lastSnap: Snap | null = null

  /** Live pixel-scale feed (`Tool.updateDiskScale`): the reference-line
   *  acquire radius is a screen distance. */
  updateDiskScale(camera: THREE.Camera, worldPerPixel: (dist: number) => number): void {
    this.refs.updateScale(camera, worldPerPixel)
  }

  /** The tool became the active one: the points the cursor rested on while
   *  another tool was active are forgotten (design §3.2). */
  activate(): void {
    this.refs.clearRing()
  }

  /** The gesture's own reference points (`ReferenceLines.resolve`). */
  private _gesturePoints(): V3[] {
    return []
  }

  /** Shift's hold on the direction the cursor shows (`shiftHold.ts`). */
  private readonly shiftHold = new ShiftHold()

  /** The level direction W runs along where `facePlaneBasis` is not what a
   *  person expects: across a plane sloped two ways (a hip roof), and, off a
   *  face, along the red axis of a horizontal plane when the drawing axes are
   *  turned. Undefined everywhere else, which keeps the usual arithmetic. */
  private _heading(normal: V3, onPlane = true): V3 | undefined {
    const [nx, ny, nz] = normal
    if (Math.abs(nx) > 1e-9 && Math.abs(ny) > 1e-9 && Math.abs(nz) > 1e-9) {
      const run = Math.hypot(nx, ny)
      return [-ny / run, nx / run, 0]
    }
    if (!onPlane || Math.abs(Math.abs(nz) - 1) > 1e-9) return undefined
    const { x, y } = drawingFrame(this.wasmScene)
    // Red standing upright leaves green level: red's heading is a quarter
    // turn right of it.
    const [hx, hy] = Math.hypot(x[0], x[1]) > 1e-6 ? [x[0], x[1]] : [y[1], -y[0]]
    const len = Math.hypot(hx, hy)
    if (hx > 0 && Math.abs(hy) <= 1e-9 * len) return undefined
    return [hx / len, hy / len, 0]
  }

  /** A line along one of the rectangle's own sides would draw it flat. */
  private readonly _edgeUnusable = (dir: [number, number, number], normal: [number, number, number]): boolean => {
    const axes = rectangleDimensionAxes(normal, this._heading(normal, this.faceStage.kind !== 'anchored'))
    return axes !== null && [axes.first, axes.second].some((a) =>
      Math.abs(dir[0] * a[0] + dir[1] * a[1] + dir[2] * a[2]) > 1 - 1e-9)
  }

  /** `_planeCursor` for an anchored gesture, then the reference lines
   *  (`resolveDrawCursor`): the point to use and the snap to draw. */
  private _anchoredCursor(snap: Snap | null, ray: Ray, plane: DrawPlane, anchor: V3): { point: V3; snap: Snap | null } | null {
    const cursor = this._planeCursor(snap, ray, plane)
    if (cursor === null) return null
    const out = resolveDrawCursor(this.refs, {
      snap, cursor, plane, anchor, lockDir: null,
      frame: () => drawingFrame(this.wasmScene),
      gesture: this._gesturePoints(),
      projected: this._snapProjected,
    })
    if (out.reference) this._snapProjected = false
    const held = this.shiftHold.resolve(anchor, out.point, out.snap, (d) => !this._edgeUnusable(d, plane.normal))
    if (held.held) this._snapProjected = false
    return { point: held.point, snap: held.snap }
  }

  /** See `Tool.snapProjected`. Set by `_planeCursor` and `_faceCursor`,
   *  where the drawing plane replaces an off-plane snap (the ground drops its
   *  height; a face or sketch plane drops it straight onto itself). */
  snapProjected(): boolean {
    // Only a gesture under way projects anything: once the stage is back to
    // idle (a commit, Esc, a context change) the last verdict must not ride
    // along on ordinary hover cues.
    // An idle hover reports what its click would do (`_idleProjected`).
    const active = this.faceStage.kind !== 'idle' || this.planeStage.kind !== 'idle'
    return active ? this._snapProjected : this._idleProjected
  }

  /** Whether the idle hover's first click would drop its snap onto the
   *  hovered face (`firstPointOnFace`); set by `_trackIdleHover`. */
  private _idleProjected = false

  /** Whether the last `_planeCursor` / `_faceCursor` moved the snap onto its plane. */
  private _snapProjected = false

  /**
   * Decide which mode governs the NEXT pointer event (same contract as the
   * other draw tools):
   *   - Already anchored in one mode: stick with it (mid-gesture).
   *   - Inside an entered object context: always face mode (drawing stays
   *     scoped to that object — no top-level plane sketch from inside).
   *   - Otherwise idle at top level: face mode if an eligible Object face is
   *     under the cursor (via `pick_face`), else plane mode (which itself
   *     resolves sketch-vs-ground via `_resolveIdleTarget`).
   */
  private _currentMode(ray?: Ray, snap: Snap | null = null): 'face' | 'plane' {
    if (this.faceStage.kind === 'anchored') return 'face'
    if (this.planeStage.kind === 'anchored') return 'plane'
    // Inside an entered object context, drawing stays scoped to that
    // object's faces — a click elsewhere is ignored by the face handler
    // rather than falling through to a top-level plane sketch.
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
    const plane = worldFacePlane(this.wasmScene, object, face, this._activeInstance)
    return plane !== null && namedPointLeavesPlane(snap, ray, plane.point, plane.normal)
  }

  /**
   * Provide a constraint plane for snap so off-plane/occluded geometry is
   * excluded while snapping during face-mode or non-ground plane/sketch-mode
   * drawing.
   *
   * - Face mode, anchored: return the already-known face plane so subsequent
   *   snaps stay on that plane.
   * - Plane mode, anchored on a NON-ground plane (sketch mode): same —
   *   return the frozen plane. Ground-anchored: no constraint (today's
   *   behavior, unchanged).
   * - Idle: pick the hovered face (if an eligible one is under the cursor)
   *   and return its plane so the FIRST-click anchor lands precisely on the
   *   face, preventing the kernel from rejecting a non-planar rectangle;
   *   absent that, a top-level hover over a non-ground sketch returns ITS
   *   plane.
   * - Idle over nothing with the view facing a vertical (or moved-frame)
   *   axis plane (picker step 7): `fallbackPlane` only — a miss lands on
   *   that plane, but the kernel is not constrained, so geometry anywhere
   *   still snaps.
   * - Otherwise (ground mode): return null (unconstrained).
   */
  snapConstraint(ray: Ray): SnapConstraint | null {
    if (this.faceStage.kind === 'anchored') {
      // Already anchored: lock to the established face plane
      return {
        constraintPlane: {
          point: this.faceStage.planePoint,
          normal: this.faceStage.normal,
        },
        // Dropped onto the plane and disclosed (`cursorOnFrozenPlane`), so
        // X-ray and Wireframe may offer hidden points through it.
        seeThroughPoints: true,
        // A snap to a named point is that point (design §2.3): Shaded mode
        // offers a corner or guide point off the plane too, and the cursor
        // drops it onto the plane and says "projected" instead of the
        // engine discarding it.
        offPlanePoints: true,
      }
    }

    if (this.planeStage.kind === 'anchored') {
      if (this.planeStage.plane.ground) return null
      return {
        constraintPlane: {
          point: this.planeStage.plane.origin,
          normal: this.planeStage.plane.normal,
        },
        // Dropped onto the plane and disclosed (`cursorOnFrozenPlane`), so
        // X-ray and Wireframe may offer hidden points through it.
        seeThroughPoints: true,
        // A snap to a named point is that point (design §2.3): Shaded mode
        // offers a corner or guide point off the plane too, and the cursor
        // drops it onto the plane and says "projected" instead of the
        // engine discarding it.
        offPlanePoints: true,
      }
    }

    // Idle plane lock (design §5.2): the first click is FREE — no
    // constraint plane. The locked plane is derived FROM that click
    // (`_resolveClickTarget`), so constraining the snap here would be
    // circular. A lock also beats face pick / sketch-hover adoption, so
    // neither of those runs below while one is active.
    if (this.idlePlaneLock !== null) return null

    // A Shift-pinned plane (planePin.ts) is a FIXED plane: the cursor is
    // held to it wherever it goes, so it constrains the snap outright.
    const pinned = this.pin.constraint()
    if (pinned !== null) return pinned

    // Over nothing, the axis plane the view faces (picker step 7) is only
    // where a miss lands: it is never sent to the kernel as a constraint, so
    // a corner or edge anywhere in the scene still snaps (and then decides
    // the plane itself, steps 3-6).
    const hover = this._idleHoverResolution(ray)
    // Inside an entered object only its own faces take a click (`_currentMode`
    // stays in face mode there, and the hover patch shows nothing else), so
    // a sketch or plane from outside it must not filter the snap either.
    if (this._activeContext !== null && hover.onFace !== true) return null
    if (hover.inferredAxis !== undefined) {
      return { fallbackPlane: { point: hover.plane.origin, normal: hover.plane.normal } }
    }
    const plane = hover.plane
    if (!plane.ground) {
      // Hidden points through the hovered face only in X-ray, where the
      // first click can adopt or be dropped onto that face; Wireframe has no
      // faces to adopt.
      return { constraintPlane: { point: plane.origin, normal: plane.normal }, seeThroughPoints: pickRenderMode() === 'xray', offPlanePoints: true }
    }
    return null
  }

  /**
   * The plane an idle click at `ray` would land on — the hovered eligible
   * face's, a hovered non-ground sketch's, else the ground — as a
   * `DrawPlane`, and the plane a Shift press pins (`onPointerMove` records
   * it into `pin` with the hover point). Falls back to the ground plane
   * for a stale face (no world normal), matching `_currentMode`'s miss.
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
      const plane = worldFacePlane(this.wasmScene, eligible.object, eligible.face, this._activeInstance)
      if (plane !== null) {
        const drawPlane = drawPlaneThrough(plane.point, plane.normal)
        if (drawPlane !== null) {
          return { plane: drawPlane, onFace: true, face: { object: eligible.object, face: eligible.face, instance: this._activeInstance, boundary: false, offObject: false } }
        }
      }
    }
    return this._resolveIdleTarget(ray, snap)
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
    if (this.faceStage.kind === 'anchored') anchored = faceStageDrawPlane(this.faceStage.planePoint, this.faceStage.normal)
    else if (this.planeStage.kind === 'anchored') anchored = this.planeStage.plane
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
    if (this.capturingInput()) return
    if (this.pin.toggle()) this._onPinChanged()
  }

  /** The plane `togglePlanePin` acts on right now: the pinned plane (it
   *  releases it), else the tracked hover plane (it pins it); null
   *  mid-gesture or before any hover. The custom pip is clickable only when
   *  this is a custom plane (view-die design §3.3). */
  pinnablePlane(): DrawPlane | null {
    if (this.capturingInput()) return null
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
    if (!this.capturingInput()) return true
    // Mid-gesture the same arrow re-locks through the anchor and so
    // releases the lock only on a plane-anchored stage (`nextGestureLockPlane`).
    return this.planeStage.kind === 'anchored'
  }

  /** The plane the view die's custom pip acts on (`customPipPlaneFor`):
   *  a pinned custom plane, a custom tracked hover, or the live custom
   *  candidate the pointer left on its way to the pip; null mid-gesture. */
  customPipPlane(): DrawPlane | null {
    if (this.capturingInput()) return null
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
    if (this.capturingInput()) return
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

  typedEntry(): string {
    return this.typed
  }

  shiftLockEngaged(): boolean {
    return this.capturingInput() && this.shiftHold.engaged
  }

  /**
   * Shift pressed/released while IDLE toggles the plane pin (planePin.ts;
   * GitHub issue 14 — "press Shift to lock the plane does nothing"): the
   * plane the last hover recorded becomes the drawing plane until Shift is
   * pressed again or Escape releases it. A pin displaces an arrow-key lock
   * (the two are different shapes of the same choice). Mid-gesture Shift
   * leaves the pin alone (the rectangle's plane is frozen at its first click) and
   * holds a direction the cursor shows (`shiftHold.ts`).
   */
  setShiftHeld(held: boolean): void {
    if (!held) this.shiftHold.release()
    // With a size half typed after a shape, Shift is the way to an inch mark.
    if (this.capturingInput() || this.retypeTyped !== '' || this._endedText !== '') {
      this.pin.markShift(held) // keep the autorepeat guard honest, never toggle
      if (held && this.capturingInput()) this.shiftHold.press()
      return
    }
    if (this.pin.setShiftHeld(held)) this._onPinChanged()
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

  onPointerMove(snap: Snap | null, ray: Ray): void {
    this._planeTracker.move(ray)
    this.refs.observeHover(snap)
    this.lastSnap = null
    if (this._currentMode(ray, snap) === 'face') {
      // Face mode
      if (this.faceStage.kind !== 'anchored') {
        this._trackIdleHover(snap, ray)
        this._clearPreview()
        // An open retype buffer owns the readout: the key router re-runs
        // this hover after every captured key, which must not wipe the
        // dimensions being typed.
        if (this.retypeTyped === '' && this._endedText === '') this.onMeasurementCb('')
        return
      }
      const { anchor, normal } = this.faceStage
      const cursorOnPlane = this._faceCursor(snap, ray)
      if (cursorOnPlane === null) {
        this._clearPreview()
        if (this.typed === '') this.onMeasurementCb('')
        return
      }
      this._lastFaceCursor = cursorOnPlane
      const heading = this._heading(normal, false)
      const corners = faceRectangleCorners(anchor, cursorOnPlane, normal, heading)
      const extents = this._planeExtents(anchor, cursorOnPlane, normal, heading)
      if (corners !== null && extents !== null) {
        this._drawRubberBandCorners(corners, !this._faceDetached(this.faceStage.object))
        this._reportMeasurement(extents[0], extents[1])
      } else {
        this._clearPreview()
        if (this.typed === '') this.onMeasurementCb('')
      }
    } else {
      // Plane mode
      if (this.planeStage.kind !== 'anchored') {
        this._trackIdleHover(snap, ray)
        this._clearPreview()
        if (this.retypeTyped === '' && this._endedText === '') this.onMeasurementCb('') // see the face-mode note
        return
      }
      const { plane, anchor } = this.planeStage
      const resolvedCursor = this._anchoredCursor(snap, ray, plane, anchor)
      const cursor = resolvedCursor === null ? null : resolvedCursor.point
      this.lastSnap = resolvedCursor === null ? null : resolvedCursor.snap
      if (cursor === null) {
        this._clearPreview()
        if (this.typed === '') this.onMeasurementCb('')
        return
      }
      this._lastPlaneCursor = cursor
      const heading = this._heading(plane.normal)
      if (plane.ground && heading === undefined) {
        // EXACT legacy ground fast path — no basis math.
        const corners = rectangleCorners([anchor[0], anchor[1]], [cursor[0], cursor[1]])
        this._drawRubberBandCorners(corners, false)
        this._reportMeasurement(Math.abs(cursor[0] - anchor[0]), Math.abs(cursor[1] - anchor[1]))
      } else {
        const corners = faceRectangleCorners(anchor, cursor, plane.normal, heading)
        const extents = this._planeExtents(anchor, cursor, plane.normal, heading)
        if (corners !== null && extents !== null) {
          this._drawRubberBandCorners(corners, false)
          this._reportMeasurement(extents[0], extents[1])
        } else {
          this._clearPreview()
          if (this.typed === '') this.onMeasurementCb('')
        }
      }
    }
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    // A press starts (or continues) a gesture: the custom pip's candidate
    // is spent.
    this._planeTracker.clearCandidate()
    // Any pointer action ends the retype window — the next rectangle has
    // begun, and typed dimensions now belong to it.
    this.disarmRetype()
    if (this.planeStage.kind === 'idle' && this.faceStage.kind === 'idle') {
      this._gestureView = this._view
      this.shiftHold.reset()
    }
    if (this._currentMode(ray, snap) === 'face') {
      this._onPointerDownFace(snap, ray)
    } else {
      this._onPointerDownPlane(snap, ray)
    }
  }

  /**
   * Typed VCB entry is available once the first corner has been placed
   * (either plane or face mode) — see the Viewport key router, which
   * routes digit/letter/arrow keys here instead of tool-switch shortcuts
   * while this returns true.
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
    return edgeUsableOn(dir, plane, this._edgeUnusable)
  }

  setReferenceEdge(ref: ReferenceEdge | null): void {
    this.refs.edgeUnusable = this._edgeUnusable
    this.refs.edge = ref?.dir ?? null
  }

  capturingInput(): boolean {
    return this.planeStage.kind === 'anchored' || this.faceStage.kind === 'anchored'
  }

  /**
   * Per-key refinement of the capture (see Tool.capturesKey). An anchored
   * gesture keeps the whole keyboard, exactly as before. The IDLE retype
   * window (a rectangle just committed, `retypeHot` set) takes only what
   * its buffer needs: a digit always opens it — the SketchUp reflex is to
   * type the dimensions straight after the second click — and once
   * something is in the buffer, the rest of the dimension grammar (unit
   * letters, separators, Backspace, Enter) follows. With the buffer EMPTY
   * every letter keeps its global meaning, so `m`/`c`/`f`/`p` still switch
   * tools right after a rectangle, and Space still resets to Select.
   */
  capturesKey(key: string): boolean {
    if (this.capturingInput()) return true
    this._checkRetype()
    if (this.retype.status() === 'ended') return this.retype.endedCaptures(key)
    if (!this.retype.isOpen) return false
    return (this.retypeTyped !== '' || key !== ',') && idleRetypeCapturesKey(key, this.retypeTyped, isDimsBufferKey)
  }

  /**
   * True while a gesture is anchored OR an idle plane lock is armed OR a
   * retype buffer is open — Escape has tool-local work to do (clear the
   * lock, drop the buffer, or step the gesture back) before a context-pop
   * is appropriate (component-edit-parity.md phase A2; see
   * `toolHasArmedGesture` in tools/types.ts). `capturingInput()` alone
   * misses the idle cases: locked-but-idle or typing-a-resize is not
   * "capturing input" but IS armed for Escape's purposes.
   */
  hasArmedGesture(): boolean {
    return this.capturingInput() || this.idlePlaneLock !== null || this.pin.current !== null || this.retypeTyped !== '' || this._endedText !== ''
  }

  /**
   * Quietly close the retype window — the Viewport calls this before an
   * explicit undo/redo/delete executes (`disarmActivePostCommitWindow`), so
   * a later Enter can never fire a wrong-action undo against a document the
   * user has since changed on purpose. Any pointer action, Escape, and
   * `cancel()` close it the same way.
   */
  disarmRetype(): void {
    this.retype.close()
    if (this.retypeTyped !== '' || this._endedText !== '') {
      this.retypeTyped = ''
      this._endedText = ''
      this.onMeasurementCb('')
    }
  }

  /** The host disarms (Undo, Redo, delete): the window ends, and typed keys
   *  after it show blocked (D38). */
  endRetype(): void {
    if (!this._isIdle() || !this.retype.isOpen) return
    this.retype.end()
    this.retypeTyped = ''
    this.onMeasurementCb('')
  }

  /** A plugin hold blanks the measurement box: the text it showed goes too,
   *  so a later key cannot extend a value no one can see. The resize window
   *  stays as it was. */
  dropIdleEntry(): void {
    if (this.capturingInput()) return
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- key name, not copy
    if (this._endedText !== '') while (this.retype.endedKey('Backspace') !== null) { /* drain */ }
    this.retypeTyped = ''
    this._endedText = ''
  }

  /** The document changed: a window another write made stale ends now, with
   *  no key needed, and its measurement clears (D37 b). */
  onDocumentChanged(): void {
    if (!this._isIdle() || !this.retype.check()) return
    this.retypeTyped = ''
    this._endedText = ''
    this.onMeasurementCb('')
  }

  private _isIdle(): boolean {
    return this.planeStage.kind === 'idle' && this.faceStage.kind === 'idle'
  }

  /** Key-time staleness (D37 a). A value half typed in the open window moves
   *  into the ended buffer, so the keys already typed are not lost. */
  private _checkRetype(): void {
    if (!this._isIdle() || !this.retype.check()) return
    const carried = this.retypeTyped
    this.retypeTyped = ''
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
    const blocked: BlockedEntry = { code: 'RetypeEnded', reason: t`Rectangle already finished. Click to start again.` }
    this.onMeasurementRaw(this.sep.decorate(typedPairReadout(text)), { blocked })
  }


  /** Say why a typed size could not be committed: unreadable, or readable
   *  but not a size. */
  private _refuse(entry: string): void {
    const parts = splitEntry(entry, 'rectangle', effectiveDecimalMark(), getLengthUnit())
    const readable = parts !== null && parts.every((p) => parseTypedLength(p) !== null)
    if (readable) {
      this.onToast(notPositive(entry))
      return
    }
    noteTypedAttempt()
    this._showTyped(entry)
  }

  /** The box showing a typed size, red when it does not read. */
  private _showTyped(buf: string): void {
    const text = typedPairReadout(buf)
    const blocked = typedEntryBlocked(buf, 'rectangle')
    if (blocked !== undefined) this.onMeasurementRaw(this.sep.decorate(text), { blocked })
    else this.onMeasurementCb(text)
  }

  typedEntryClass(): EntryClass | null {
    return openEntryClass(this.typed || this.retypeTyped, 'rectangle')
  }

  showTypedEntry(): void {
    this._showTyped(this.typed || this.retypeTyped)
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      // Esc from idle forgets the points the cursor rested on (design §3.2).
      if (!this.capturingInput()) this.refs.clearRing()
      // Idle with a retype BUFFER open: Escape drops it and stops there
      // ("never mind, the rectangle stays as drawn") — the same "armed"
      // verdict `hasArmedGesture()` gives the Viewport, so the two agree on
      // which Escape the tool consumes. An open-but-untyped window is NOT
      // armed: it closes quietly and Escape goes on to its usual meaning
      // (plane lock, then the host's context pop), so a rectangle just
      // drawn never costs an extra Escape.
      if (!this.capturingInput() && (this.retypeTyped !== '' || this._endedText !== '')) {
        this.disarmRetype()
        return
      }
      if (!this.capturingInput()) this.disarmRetype()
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
      // Aborting an in-progress gesture keeps the plane lock: the lock is
      // an idle aiming choice, cleared only by an idle Escape or toggle
      // (parity across all four draw tools — LineTool's _endChain path).
      const lock = this.idlePlaneLock
      const pinned = this.pin.current
      this.cancel()
      this.idlePlaneLock = lock
      this.pin.restore(pinned)
      return
    }

    if (!this.capturingInput()) {
      // Ended window: typed keys it takes show blocked (D39); the rest falls through.
      this._checkRetype()
      if (this.retype.status() === 'ended' && this.retype.endedCaptures(ev.key)) {
        this._showEnded(this.retype.endedKey(ev.key))
        return
      }
      // Idle retype window (see `RetypeHot`): the keys `capturesKey` admits
      // edit the buffer; Enter resizes the just-committed rectangle.
      if (this.retype.isOpen && (this.capturesKey(ev.key) || extendsEntry(this.retypeTyped, ev.key))) {
        if (ev.key === 'Enter') {
          const dims = parseDimensionsToMeters(this.retypeTyped)
          if (dims !== null) this._retypeCommit(dims[0], dims[1], this.retypeTyped)
          else if (this.retypeTyped !== '') this._refuse(this.retypeTyped)
          return
        }
        this.retypeTyped = typeDims(this.retypeTyped, ev.key)
        if (this.retypeTyped === '') this.onMeasurementCb('')
        else this._showTyped(this.retypeTyped)
        return
      }
      // Idle plane lock via arrow keys (design §5.2) — consumed by neither
      // hover nor preview, only by the next first click.
      if (ev.key === 'ArrowRight' || ev.key === 'ArrowLeft' || ev.key === 'ArrowUp' || ev.key === 'ArrowDown') {
        // Keydown autorepeat would flip the lock on every repeat (a held
        // arrow alternating plane and face); only the first press counts.
        if (ev.repeat) return
        this.idlePlaneLock = nextIdlePlaneLock(this.idlePlaneLock, ev.key)
        this.pin.clear() // an arrow lock displaces a Shift pin, and vice versa
        this._planeTracker.clearCandidate() // and ends the custom pip's candidate
        // A fresh/changed lock has no tracked hover yet (design §6 bullet 1).
        this._lastIdleHoverPoint = null
        this._idleInferred = null
      }
      return
    }

    // Mid-gesture plane re-lock (design §2a): once the first corner is
    // placed, an arrow key still re-locks the plane — through that
    // ALREADY-PLACED anchor, not the cursor — since nothing has reached the
    // kernel yet (the rectangle commits only on the second click).
    //
    // A FACE-anchored first corner takes the lock too (GitHub #51: a click
    // on a box's corner lands on the wall facing the camera, and no arrow
    // could then reach the ground). The lock wins over the face pick
    // exactly as it does when pressed before the click: the gesture leaves
    // the face for the locked plane through the anchor, and releasing the
    // lock puts it back on that face. Inside an entered object, drawing
    // stays on that object's faces (`_currentMode`), so the face holds.
    if (ev.key === 'ArrowRight' || ev.key === 'ArrowLeft' || ev.key === 'ArrowUp' || ev.key === 'ArrowDown') {
      // Keydown autorepeat would flip the lock on every repeat (a held
      // arrow alternating plane and face); only the first press counts.
      if (ev.repeat) return
      if (this.faceStage.kind === 'anchored') {
        if (this._activeContext !== null) return
        const fromFace = this.faceStage
        const { anchor } = fromFace
        const natural = groundNaturalTarget(this._editContext, anchor, this._gestureView, getDrawingAxes(this.wasmScene))
        const next = nextGestureLockPlane(null, ev.key, anchor, natural, getDrawingAxes(this.wasmScene), this._editContext)
        if (next.lock === null) return // Down with no lock: nothing to release
        this.idlePlaneLock = next.lock
        this.shiftHold.replane(next.plane.normal, (d) => !this._edgeUnusable(d, next.plane.normal))
        // A lock displaces a Shift pin mid-gesture too (the idle rule), so
        // after the commit or an Escape only one plane choice is left.
        if (next.lock !== null) this.pin.clear()
        this.faceStage = { kind: 'idle' }
        this.planeStage = { kind: 'anchored', plane: next.plane, target: next.target, anchor, natural, fromFace }
        this._lastFaceCursor = null
        this._lastPlaneCursor = null
        this._clearPreview()
        this.onMeasurementCb('')
        return
      }
      if (this.planeStage.kind === 'anchored') {
        const { anchor, natural, fromFace } = this.planeStage
        const next = nextGestureLockPlane(
          this.idlePlaneLock, ev.key, anchor, natural, getDrawingAxes(this.wasmScene), this._editContext,
        )
        this.idlePlaneLock = next.lock
        this.shiftHold.replane(next.plane.normal, (d) => !this._edgeUnusable(d, next.plane.normal))
        // A lock displaces a Shift pin mid-gesture too (the idle rule), so
        // after the commit or an Escape only one plane choice is left.
        if (next.lock !== null) this.pin.clear()
        if (next.lock === null && fromFace !== undefined) {
          this.planeStage = { kind: 'idle' }
          this.faceStage = fromFace
        } else {
          this.planeStage = { kind: 'anchored', plane: next.plane, target: next.target, anchor, natural, fromFace }
        }
        this._lastPlaneCursor = null
        this._lastFaceCursor = null
        this._clearPreview()
        this.onMeasurementCb('')
        return
      }
    }

    if (ev.key === 'Enter') {
      // Each component goes through the length grammar, so explicit units
      // work (and can be mixed) regardless of the display format —
      // "1cm,100mm", "5',23\"" — while bare numbers stay in display units.
      const dims = parseDimensionsToMeters(this.typed)
      if (dims !== null) this._commitTyped(dims[0], dims[1])
      else if (this.typed !== '') this._refuse(this.typed)
      return
    }

    // Feed digits, dot, separators, explicit-unit tokens, Backspace into
    // the buffer (editDimsBuffer applies the grammar rules).
    if (isEntryKey(this.typed, ev.key, isDimsBufferKey)) {
      this.typed = typeDims(this.typed, ev.key)
      this._showTyped(this.typed)
    }
  }

  cancel(): void {
    this.shiftHold.release()
    this._planeTracker.clearIdle()
    this.lastSnap = null
    this.refs.endGesture()
    this.planeStage = { kind: 'idle' }
    this.faceStage = { kind: 'idle' }
    this.typed = ''
    this.retype.close()
    this.retypeTyped = ''
    this._endedText = ''
    this._lastPlaneCursor = null
    this._lastFaceCursor = null
    this.idlePlaneLock = null
    this.pin.clear()
    this._lastIdleHoverPoint = null
    this._idleInferred = null
    this._clearPreview()
    this.onMeasurementCb('')
  }

  /**
   * A new/loaded document replaced the Scene: reset. Called by the Viewport from `notifyLoaded`.
   */
  onDocumentReset(): void {
    this._planeTracker.reset()
    this.cancel()
    this.refs.clearRing()
    this.sep.reset()
    // A new document's handles can reuse the old one's: no memoized pick
    // or hover memory may outlive it.
    this._pickCache.clear()
  }

  /**
   * Undo or redo ran under the tool. A gesture whose face or sketch is gone
   * or has moved ends, since its next click could only be refused; the plane
   * lock and pin stay, as on Escape. Any other gesture goes on, and what it
   * could still go back to (`natural`, `fromFace`) is checked the same way.
   */
  onHistoryChanged(): void {
    if (this.faceStage.kind !== 'idle') {
      if (!heldFaceStands(this.wasmScene, this.faceStage, this._activeInstance)) this._endStaleGesture()
    } else if (this.planeStage.kind !== 'idle') {
      // Detached draws on the frozen plane alone: a removed sketch ends nothing.
      if (!this.sep.on && !heldPlaneStands(this.wasmScene, this.planeStage)) {
        this._endStaleGesture()
        return
      }
      const { natural, fromFace } = this.planeStage
      this.planeStage = {
        ...this.planeStage,
        target: withoutStaleSketch(this.wasmScene, this.planeStage).target,
        natural: withoutStaleSketch(this.wasmScene, natural),
        fromFace: fromFace !== undefined && heldFaceStands(this.wasmScene, fromFace, this._activeInstance)
          ? fromFace
          : undefined,
      }
    }
  }

  private _endStaleGesture(): void {
    const lock = this.idlePlaneLock
    const pinned = this.pin.current
    this.cancel()
    this.idlePlaneLock = lock
    this.pin.restore(pinned)
  }

  /** Ctrl/Cmd clean tap (Viewport-driven; a bare Ctrl never reaches onKey):
   *  flip Detached for the next rectangle (separate-shapes design §6.1). */
  toggleDetached(): void {
    this.sep.toggle()
  }

  /** Whether Detach is on. */
  get detachedOn(): boolean {
    return this.sep.on
  }

  /**
   * The two dimensions of a rubber band, in the order `_commitTyped` applies
   * a typed `W,D` pair: W along `rectangleDimensionAxes(normal).first`, D
   * along `.second` — width across the surface, then height up it (X then Y
   * on a horizontal plane, like the ground).
   *
   * Deliberately NOT derived from the spacing of the four preview corners.
   * `faceRectangleCorners` swaps corners B and D when the drag's two signed
   * extents have opposite signs (to keep the winding CCW from +normal), so
   * corner spacing reports the pair the other way round for half of all
   * drags. Measuring along the same two axes the typed paths apply the pair
   * to is what keeps the readout and the commit talking about the same two
   * numbers.
   */
  private _planeExtents(anchor: V3, cursor: V3, normal: V3, heading?: V3): [number, number] | null {
    const axes = rectangleDimensionAxes(normal, heading)
    if (axes === null) return null
    const [w, d] = projectOntoAxes(anchor, cursor, axes)
    return [Math.abs(w), Math.abs(d)]
  }

  /**
   * The corners of a typed `w × d` on a non-ground plane: `w` along the
   * plane's first dimension axis and `d` along its second, each growing the
   * way the cursor was heading from the anchor. An axis the cursor has not
   * moved along (to within `HEADING_EPSILON`) takes the on-screen default of
   * `defaultGrowthSigns` — right and up, +X then +Y on a horizontal plane.
   * Null only for a degenerate normal.
   */
  private _typedCorners(anchor: V3, cursor: V3, normal: V3, w: number, d: number, heading?: V3): [V3, V3, V3, V3] | null {
    const axes = rectangleDimensionAxes(normal, heading)
    if (axes === null) return null
    const { first, second } = axes
    const [dw, dd] = projectOntoAxes(anchor, cursor, axes)
    // Turned axes grow toward +red and +green.
    const [defW, defD] = heading !== undefined ? [1, 1] : defaultGrowthSigns(normal, axes)
    const sw = Math.abs(dw) < HEADING_EPSILON ? defW : dw < 0 ? -1 : 1
    const sd = Math.abs(dd) < HEADING_EPSILON ? defD : dd < 0 ? -1 : 1
    const b: V3 = [anchor[0] + first[0] * sw * w, anchor[1] + first[1] * sw * w, anchor[2] + first[2] * sw * w]
    const c: V3 = [b[0] + second[0] * sd * d, b[1] + second[1] * sd * d, b[2] + second[2] * sd * d]
    const dd3: V3 = [anchor[0] + second[0] * sd * d, anchor[1] + second[1] * sd * d, anchor[2] + second[2] * sd * d]
    return [anchor, b, c, dd3]
  }

  /**
   * Second click on a FREE pick (see displayedValue.ts): commit the W × D
   * the measurement box shows, through the typed path, so the rectangle is
   * exactly what typing that text would make. `normal` null = the ground
   * fast path (|dx|, |dy|). Returns false (caller commits the raw click)
   * for a hard snap, a degenerate normal, or a displayed side of zero.
   */
  private _commitDisplayed(snap: Snap | null, anchor: V3, cursor: V3, normal: V3 | null, heading?: V3): boolean {
    if (!isFreePick(snap, anchor)) return false
    let ext: [number, number] | null
    if (normal === null) ext = [Math.abs(cursor[0] - anchor[0]), Math.abs(cursor[1] - anchor[1])]
    else ext = this._planeExtents(anchor, cursor, normal, heading)
    if (ext === null) return false
    const w = displayedLength(ext[0])
    const d = displayedLength(ext[1])
    if (!(w > 0) || !(d > 0)) return false
    if (this.planeStage.kind === 'anchored') this._lastPlaneCursor = cursor
    else this._lastFaceCursor = cursor
    this._commitTyped(w, d)
    return true
  }

  /** Report the live W × D measurement. */
  private _reportMeasurement(width: number, depth: number): void {
    if (this.typed !== '') {
      this._showTyped(this.typed)
      return
    }
    this.onMeasurementCb(`${formatLength(width)} × ${formatLength(depth)}`)
  }

  /**
   * Commit an exact width × depth rectangle from the typed VCB buffer, using
   * the current rubber-band cursor side (or +,+ default) to pick the growth
   * direction along each axis. Dispatches to plane or face mode depending
   * on which stage is anchored.
   */
  private _commitTyped(w: number, d: number): void {
    if (this.planeStage.kind === 'anchored') {
      const { plane, target, anchor } = this.planeStage
      // Sign of growth along each axis follows the last rubber-band cursor
      // position (so typing matches the direction the user was dragging);
      // default +,+ if the cursor hasn't moved yet.
      const cursor = this._lastPlaneCursor ?? anchor

      let corners: [V3, V3, V3, V3]
      const heading = this._heading(plane.normal)
      if (plane.ground && heading === undefined) {
        // EXACT legacy ground fast path — no basis math.
        const signX = cursor[0] - anchor[0] < 0 ? -1 : 1
        const signY = cursor[1] - anchor[1] < 0 ? -1 : 1
        const farCorner: [number, number] = [anchor[0] + signX * w, anchor[1] + signY * d]
        corners = rectangleCorners([anchor[0], anchor[1]], farCorner)
      } else {
        const typed = this._typedCorners(anchor, cursor, plane.normal, w, d, heading)
        if (typed === null) {
          this.cancel()
          return
        }
        corners = typed
      }

      const keep = this._keepGesture()
      this.planeStage = { kind: 'idle' }
      this.typed = ''
      this._lastPlaneCursor = null
      this._clearPreview()
      this.onMeasurementCb('')
      const before = this.retype.mark()
      if (this.retype.ownWrite(() => this._commitPlaneRectangle(target, corners, plane))) {
        this._armRetype({ mode: 'plane', plane, target, anchor, far: corners[2], detached: this.sep.on }, before)
      } else {
        keep()
      }
    } else if (this.faceStage.kind === 'anchored') {
      const { object, face, normal, anchor } = this.faceStage
      const corners = this._typedCorners(anchor, this._lastFaceCursor ?? anchor, normal, w, d, this._heading(normal, false))
      if (corners === null) {
        this.cancel()
        return
      }

      const keep = this._keepGesture()
      this.faceStage = { kind: 'idle' }
      this.typed = ''
      this._lastFaceCursor = null
      this._clearPreview()
      this.onMeasurementCb('')
      const before = this.retype.mark()
      if (this.retype.ownWrite(() => this._commitFaceCorners(object, face, corners))) {
        this._armRetype({ mode: 'face', object, face, normal, anchor, far: corners[2], detached: this._faceDetached(object) }, before)
      } else {
        keep()
      }
    }
  }

  /** The gesture as it is now, to put back if the kernel refuses the commit:
   *  the placed corner and the typed size are not lost to a refusal. */
  private _keepGesture(): () => void {
    const { planeStage, faceStage, typed, _lastPlaneCursor, _lastFaceCursor } = this
    return () => {
      this.planeStage = planeStage
      this.faceStage = faceStage
      this.typed = typed
      this._lastPlaneCursor = _lastPlaneCursor
      this._lastFaceCursor = _lastFaceCursor
      if (typed !== '') this._showTyped(typed)
    }
  }

  /** A click with a readable size typed commits that size, as Push/Pull does.
   *  `cursor` (when the click gives one) says which way the rectangle grows. */
  private _commitTypedClick(cursor: V3 | null): boolean {
    // The click uses the typed value, so one it leaves in the box was refused.
    if (this.typed !== '') noteTypedAttempt()
    // Text that does not read: the click commits nothing.
    if (typedEntryBlocked(this.typed, 'rectangle') !== undefined) {
      this._showTyped(this.typed)
      return true
    }
    const dims = parseDimensionsToMeters(this.typed)
    if (dims === null) return false
    if (cursor !== null) {
      if (this.planeStage.kind === 'anchored') this._lastPlaneCursor = cursor
      else this._lastFaceCursor = cursor
    }
    this.lastSnap = null
    this._commitTyped(dims[0], dims[1])
    return true
  }

  /** Open the retype window on a rectangle that just committed successfully
   *  (only if the commit recorded a history step: see `RetypeWindow.armRecorded`). */
  private _armRetype(spec: RetypeSpec, before: RetypeMark): void {
    this.retypeTyped = ''
    this.retype.armRecorded(spec, before)
  }

  /**
   * The corners a retype of the hot rectangle to `w × d` produces: the same
   * anchor, each dimension growing the way the committed rectangle did
   * (the sign of `far − anchor` along each plane axis), built by the very
   * helper a second click uses, so a retyped rectangle is indistinguishable
   * from one clicked at that far corner. Null for a degenerate size.
   */
  private _retypeCorners(hot: RetypeSpec, w: number, d: number): [V3, V3, V3, V3] | null {
    const { anchor, far } = hot
    const heading = hot.mode === 'plane' ? this._heading(hot.plane.normal) : this._heading(hot.normal, false)
    if (hot.mode === 'plane' && hot.plane.ground && heading === undefined) {
      const signX = far[0] - anchor[0] < 0 ? -1 : 1
      const signY = far[1] - anchor[1] < 0 ? -1 : 1
      if (w < RECTANGLE_MIN_SIDE || d < RECTANGLE_MIN_SIDE) return null
      return rectangleCorners([anchor[0], anchor[1]], [anchor[0] + signX * w, anchor[1] + signY * d])
    }
    const normal = hot.mode === 'plane' ? hot.plane.normal : hot.normal
    const typed = this._typedCorners(anchor, far, normal, w, d, heading)
    if (typed === null) return null
    // Rebuilt at the new far corner by the very helper a second click uses,
    // so the retyped rectangle winds exactly as a clicked one would.
    return faceRectangleCorners(anchor, typed[2], normal, heading)
  }

  /**
   * Resize the just-committed rectangle to the typed `w × d` through the
   * shared window (retypeWindow.ts): one guarded scene undo, then the same
   * commit path with corners rebuilt at the new far corner — ONE undo step
   * for the final rectangle, as if it had been drawn that size. The window
   * stays open afterwards so another size can be typed.
   */
  private _retypeCommit(w: number, d: number, typedText: string): void {
    const spec = this.retype.spec
    this.retypeTyped = ''
    this.onMeasurementCb('')
    if (spec === null) return
    const corners = this._retypeCorners(spec, w, d)
    if (corners === null) return
    const outcome = this.retype.apply(
      (hot) => this._commitHot(hot, corners),
      (hot) => {
        const original = this._retypeCorners(hot, ...this._retypeDims(hot))
        return original !== null && this._commitHot(hot, original)
      },
      (hot) => ({ ...hot, far: corners[2] }),
    )
    if (outcome === 'stale') {
      // Found too late: the window is over and the text goes back (D41).
      let shown: string | null = null
      for (const ch of typedText) shown = this.retype.endedKey(ch)
      this._showEnded(shown)
    }
  }

  /** Lay `corners` down through the hot record's own commit path. */
  private _commitHot(hot: RetypeSpec, corners: [V3, V3, V3, V3]): boolean {
    return hot.mode === 'plane'
      ? this._commitPlaneRectangle(hot.target, corners, hot.plane, hot.detached)
      : this._commitFaceCorners(hot.object, hot.face, corners, hot.detached)
  }

  /** The committed rectangle's own `w × d` (from anchor → far), for
   *  redrawing it as-was after a refused retype. */
  private _retypeDims(hot: RetypeSpec): [number, number] {
    const { anchor, far } = hot
    const heading = hot.mode === 'plane' ? this._heading(hot.plane.normal) : this._heading(hot.normal, false)
    if (hot.mode === 'plane' && hot.plane.ground && heading === undefined) {
      return [Math.abs(far[0] - anchor[0]), Math.abs(far[1] - anchor[1])]
    }
    const normal = hot.mode === 'plane' ? hot.plane.normal : hot.normal
    return this._planeExtents(anchor, far, normal, heading) ?? [0, 0]
  }

  // ------------------------------------------------------------------ plane mode

  private _onPointerDownPlane(snap: Snap | null, ray: Ray): void {
    if (this.planeStage.kind === 'idle') {
      // First click: resolve (and freeze) the plane/target, then anchor.
      const resolved = this._resolveClickTarget(snap, ray)
      if (resolved === null) return
      const { plane, target } = resolved
      const anchor = this._idleReferenceAt(snap, ray)?.point ?? this._planeCursor(snap, ray, plane)
      if (anchor === null) return
      // What a mid-gesture arrow-key lock reverts to when toggled back off
      // (design §2a). No lock active for THIS click: `resolved` already IS
      // the unlocked (sketch-hover-or-ground) resolution — reuse it at zero
      // extra cost. A lock WAS active: its branch never probes sketch-hover
      // ("an active lock beats face pick and sketch-hover adoption" means
      // the probe itself never runs — design §5.2), so there is no hover
      // result to remember; fall back to ground rather than reopen that
      // probe here.
      // A Shift pin's first click resolves to the pinned plane itself,
      // which is exactly what a later arrow-lock release should revert to.
      const natural = this.idlePlaneLock !== null
        ? groundNaturalTarget(this._editContext, anchor, this._gestureView, getDrawingAxes(this.wasmScene))
        : resolved
      this.planeStage = { kind: 'anchored', plane, target, anchor, natural }
      this.refs.beginGesture(this.wasmScene, snap, anchor, ray)
      this._lastPlaneCursor = null
    } else {
      // Second click: commit the rectangle.
      const { plane, target, anchor } = this.planeStage
      const resolvedCursor = this._anchoredCursor(snap, ray, plane, anchor)
      if (this._commitTypedClick(resolvedCursor?.point ?? null)) return
      if (resolvedCursor === null) return
      const cursor = resolvedCursor.point
      // What the commit sees is the snap the cue showed (a reference line is a hard pick).
      const pickSnap = resolvedCursor.snap
      this.lastSnap = null

      const heading = this._heading(plane.normal)
      if (plane.ground && heading === undefined) {
        // Skip degenerate rectangles (same point, or zero area).
        //
        // PER-AXIS on purpose, and deliberately NOT harmonised with the
        // kernel's `tol::POINT_MERGE` (1e-9). This is not asking "are these
        // two points the same?" the way a segment gate does — a rectangle
        // whose corners are far apart in x but coincident in y has two
        // distinct corners and no area at all, so an axis that collapses is
        // what makes it degenerate. The bound is also an order of magnitude
        // STRICTER than POINT_MERGE, which is the safe direction: the tool
        // refuses a sliver the kernel would have accepted, and there is no
        // width where the tool commits a rectangle whose corners the kernel
        // then merges. Loosening this toward POINT_MERGE would open exactly
        // that window.
        if (
          Math.abs(anchor[0] - cursor[0]) < RECTANGLE_MIN_SIDE ||
          Math.abs(anchor[1] - cursor[1]) < RECTANGLE_MIN_SIDE
        ) {
          return
        }
        // A free pick commits the DISPLAYED W × D, exactly as if typed.
        if (this._commitDisplayed(pickSnap, anchor, cursor, null)) return
        const keep = this._keepGesture()
        this.planeStage = { kind: 'idle' }
        this.typed = ''
        this._lastPlaneCursor = null
        this._clearPreview()
        this.onMeasurementCb('')
        const corners = rectangleCorners([anchor[0], anchor[1]], [cursor[0], cursor[1]])
        const before = this.retype.mark()
        if (this.retype.ownWrite(() => this._commitPlaneRectangle(target, corners, plane))) {
          this._armRetype({ mode: 'plane', plane, target, anchor, far: corners[2], detached: this.sep.on }, before)
        } else {
          keep()
        }
      } else {
        const corners = faceRectangleCorners(anchor, cursor, plane.normal, heading)
        if (corners === null) return // degenerate — ignore
        if (this._commitDisplayed(pickSnap, anchor, cursor, plane.normal, heading)) return
        const keep = this._keepGesture()
        this.planeStage = { kind: 'idle' }
        this.typed = ''
        this._lastPlaneCursor = null
        this._clearPreview()
        this.onMeasurementCb('')
        const before = this.retype.mark()
        if (this.retype.ownWrite(() => this._commitPlaneRectangle(target, corners, plane))) {
          this._armRetype({ mode: 'plane', plane, target, anchor, far: corners[2], detached: this.sep.on }, before)
        } else {
          keep()
        }
      }
    }
  }

  /** Commit a rectangle loop (four `draft_add_segment` calls) as ONE draft
   *  on `target`'s plane — the plane is the drafting context, so the loop
   *  lowers into whatever lies under it (face topology, an owned sketch, or
   *  a free sketch). Used by ground, non-ground plane and sketch mode (the
   *  face-mode click path commits through `_commitFaceCorners`). */
  private _commitPlaneRectangle(target: SketchTarget, corners: [V3, V3, V3, V3], plane: DrawPlane, detached = this.sep.on): boolean {
    try {
      const { result: regionsCreated, report } = runDraft(
        this.wasmScene,
        draftTargetFromSketchTarget(target, detached, plane),
        t`Rectangle`,
        (d) => this._addLoop(d, corners),
        { twinIfUnchanged: true },
      )
      refreshAfterDraft(report, {
        onToast: (m) => this.onToast(m),
        onObject: (o) => this.onFaceImprint(o),
        onSketch: (sketchHandle) => this.onCommit({ sketchHandle, regionsCreated }),
      })
      return true
    } catch (err) {
      this._toastError(err)
      return false
    }
  }

  /** The four edges 0→1, 1→2, 2→3, 3→0; returns the last segment's regions. */
  private _addLoop(d: bigint, corners: readonly [V3, V3, V3, V3]): bigint[] {
    return addDraftLoop(this.wasmScene, d, corners, null)
  }

  private _toastError(err: unknown): void {
    const code = parseKernelErrorCode(err)
    const rawMsg = err instanceof Error ? err.message : String(err)
    const message = kernelErrorMessage(code ?? 'Unknown', rawMsg)
    this.onToast(message, code ?? undefined)
  }

  // ------------------------------------------------------------------ face mode

  private _onPointerDownFace(snap: Snap | null, ray: Ray): void {
    if (this.faceStage.kind === 'idle') {
      // First click: anchor on the eligible face under the cursor
      if (snap === null) return

      const eligible = this._facePickAt(snap, ray)
      if (eligible === null) return

      const { normal } = eligible
      // On the face's plane: a hidden point that is no part of the face
      // (X-ray) drops onto it, disclosed, like the later clicks.
      const first = firstPointOnFace(this.wasmScene, eligible, this._activeInstance, snap, ray)
      const anchor: V3 = first.point
      this._snapProjected = first.projected

      this.faceStage = {
        kind: 'anchored',
        object: eligible.object,
        face: eligible.face,
        normal,
        planePoint: anchor,
        anchor,
      }
      this._lastFaceCursor = null
    } else {
      // Second click: commit the face imprint
      const { object, face, normal, anchor } = this.faceStage

      const cursorOnPlane = this._faceCursor(snap, ray)
      if (this._commitTypedClick(cursorOnPlane)) return
      if (cursorOnPlane === null) return

      const heading = this._heading(normal, false)
      const corners = faceRectangleCorners(anchor, cursorOnPlane, normal, heading)
      if (corners === null) return // degenerate — ignore
      if (this._commitDisplayed(this._faceReferenceSnap ?? snap, anchor, cursorOnPlane, normal, heading)) return

      const keep = this._keepGesture()
      this.faceStage = { kind: 'idle' }
      this.typed = ''
      this._lastFaceCursor = null
      this._clearPreview()
      this.onMeasurementCb('')

      const before = this.retype.mark()
      if (this.retype.ownWrite(() => this._commitFaceCorners(object, face, corners))) {
        this._armRetype({ mode: 'face', object, face, normal, anchor, far: corners[2], detached: this._faceDetached(object) }, before)
      } else {
        keep()
      }
    }
  }

  /**
   * The cursor's position on the anchored face plane: the SNAPPED point when
   * one is available — `snapConstraint` already holds every face-mode snap
   * to this plane, so an `Endpoint`/`Midpoint`/`On Edge` chip is honoured
   * exactly, the opposite corner landing ON the snapped corner rather than
   * a sub-pixel off it — else the raw ray∩plane intersection (nothing
   * snapped: past the face's extent, or no kernel candidate). A snap that
   * somehow sits off the plane (never, by the constraint's construction —
   * a defensive check only) falls back to the ray too, so the imprint can
   * never be handed an off-plane corner. Before this, the rubber band and
   * the commit both used ray∩plane unconditionally while the chip claimed
   * a snap the rectangle did not take.
   */
  private _faceCursor(snap: Snap | null, ray: Ray): V3 | null {
    if (this.faceStage.kind !== 'anchored') return null
    const { planePoint, normal } = this.faceStage
    const at = cursorOnFrozenPlane(snap, ray, planePoint, normal)
    this._snapProjected = at?.projected ?? false
    this._faceReferenceSnap = null
    if (at === null) return null
    // The reference edge's lines, on the face.
    const hit = faceEdgeSnap(this.refs, {
      snap, cursor: at.point,
      plane: faceStageDrawPlane(planePoint, normal),
      anchor: this.faceStage.anchor,
      projected: at.projected,
      frame: () => drawingFrame(this.wasmScene),
    })
    const held = this.shiftHold.resolve(this.faceStage.anchor, hit?.point ?? at.point, hit?.snap ?? snap, (d) => !this._edgeUnusable(d, normal))
    this._faceReferenceSnap = held.held ? held.snap : hit?.snap ?? null
    this.lastSnap = this._faceReferenceSnap
    if (hit === null && !held.held) return at.point
    this._snapProjected = false
    return held.point
  }

  /** Draw a rectangle loop of 4 explicit world-space corners on the given
   *  face (one draft; the engine decides which edges become face topology).
   *  True when the kernel accepted it (false = refused, toasted). */
  private _commitFaceCorners(object: bigint, face: bigint, corners: [V3, V3, V3, V3], detached = this._faceDetached(object)): boolean {
    try {
      const { result: regionsCreated, report } = runDraft(
        this.wasmScene,
        { kind: 'face', object, face, instance: this._activeInstance, ...(detached ? { detached: true as const } : {}) },
        t`Rectangle`,
        (d) => this._addLoop(d, corners),
        { twinIfUnchanged: true },
      )
      refreshAfterDraft(report, {
        onToast: (m) => this.onToast(m),
        onObject: (o) => this.onFaceImprint(o),
        onSketch: (sketchHandle) => this.onCommit({ sketchHandle, regionsCreated }),
      })
      return true
    } catch (err) {
      this._toastError(err)
      return false
    }
  }

  // ------------------------------------------------------------------ preview

  /**
   * Emit a LineSegments preview for a closed 4-corner loop. Corners are used
   * exactly as given — the preview's depth bias (PREVIEW_LINE_STYLE,
   * depthPolicy.ts) settles coincidence with the ground/committed lines, so
   * no z-lift.
   *
   * @param corners  Four world-space xyz corners in order.
   */
  private _drawRubberBandCorners(corners: readonly [V3, V3, V3, V3], joinsFace: boolean): void {
    this._clearPreview()
    const [c0, c1, c2, c3] = corners
    const pts = new Float32Array([
      ...c0, ...c1,
      ...c1, ...c2,
      ...c2, ...c3,
      ...c3, ...c0,
    ])
    this.preview.add(makeFatSegments(pts, this.sep.previewStyle(joinsFace)))
  }

  /** Detached on this face: the toggle, or a locked Object (its face is
   *  never imprinted; the kernel opens a free sketch there). */
  private _faceDetached(object: bigint): boolean {
    return this.sep.on || faceDrawsDetached(this.wasmScene, object)
  }

  private _clearPreview(): void {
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
