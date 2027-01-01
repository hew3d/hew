/**
 * RotateTool — SketchUp-style rotation about an arbitrary axis, driven by a
 * live "protractor" widget (a screen-constant disk that shows, and lets you
 * lock, the rotation axis before you commit to it).
 *
 * The protractor (a 360° ring lying in the rotation plane, centered on the
 * cursor) is visible the moment the tool is active. Its NORMAL is the rotation
 * axis; the ring is colored by that axis (X=red / Y=green / Z=blue, blue by
 * default because the ground plane's normal is +Z), or neutral purple when the
 * axis is off every world axis. This makes the axis you're about to rotate
 * around visible up front — the single biggest source of "the rotation went
 * somewhere I didn't expect", especially for cylinders, whose curved side
 * offers no face to infer an axis from.
 *
 * Axis inference & locking (works from the idle/hover phase onward, so you can
 * settle the axis BEFORE placing the center — the SketchUp order):
 *   - Hover a face  → axis = that face's normal.
 *   - Hover an edge → axis = the edge's direction (spin about the edge).
 *   - Otherwise     → axis = world +Z (ground-plane spin).
 *   - Shift toggles a lock on the current axis (the ring renders at full
 *     opacity with a short normal tick so the lock is obvious). Toggle, not
 *     hold — matches Slice/Protractor.
 *   - Arrow keys force-lock a world axis: → X, ← Y, ↑ Z; ↓ clears the lock
 *     and returns to inference. Locking with an arrow is how you tip a
 *     cylinder onto its side (see the status hint).
 *
 * Gesture (three-click), once the axis is settled:
 *   1. Click  : set the pivot (center of rotation). The axis is captured here.
 *   2. Click  : set the start-reference point (the 0° arm).
 *   3. Move   : sweep — a ghost of the selection rotates live; the angle snaps
 *               to 15° increments unless a value is typed. The protractor draws
 *               a dim baseline arm (0°) and a colored swept arm at the angle.
 *   4. Click  : commit the rotation by the live delta about the pivot (a single
 *               node → its per-kind transform; a multi-selection → one
 *               transform_selection call, one undo step).
 *   5. Esc    : cancel the gesture (and clear any axis lock).
 *
 * Numeric VCB (while sweeping): type digits / . / - to build an angle buffer;
 * Enter commits that exact number of DEGREES (unitless) about the effective
 * axis.
 *
 * Copy: tapping the platform copy modifier toggles copy mode — a DURABLE
 * toggle (not hold-to-copy), so an exact angle can still be typed with the
 * modifier long released (mirrors MoveTool's idiom exactly, incl. the
 * per-platform Option/Ctrl split — see `platform.ts`'s `COPY_MODIFIER_KEY`
 * and MoveTool's module doc for the full mac-vs-other-platforms mechanics).
 * While on, the readout is prefixed "Copy ·", the cursor grows a `+` badge,
 * and the commit becomes a
 * duplicate: one `duplicate_selection_array` call (count 1, ONE undo step)
 * carrying the COMMITTED rotation affine (`rotateAboutPivotAxis`) in place
 * of a plain transform — the clones become the new selection so a
 * follow-up rotation chains off them. Sketch selections copy too (see
 * `transformSelection.duplicateSketchSelectionByAffine`), split per target
 * sketch by whether the rotation maps that sketch's plane onto itself: an
 * in-plane rotation (axis normal to the sketch, pivot anywhere on it — the
 * spokes/petals/bolt-ring case) REPLAYS the rotated geometry into the SAME
 * sketch, one undo step per source sketch, so sticky merging and later
 * cross-copy drawing keep working; anything else (out-of-plane, or a
 * 180°-about-an-in-plane-axis flip) copies via `copy_sketch_islands` (Move's
 * out-of-plane kernel primitive) onto one new sketch built with the rotation
 * baked in, also one undo step per source sketch. Tapping the modifier again
 * returns to plain Rotate.
 *
 * Array copy (SketchUp's N× / N÷): immediately after a copy commits, typing
 * `3x` (or `x3`, `*3` — both token orders) + Enter re-resolves into 3 total
 * copies continuing at the SAME angular step; `3/` (or `/3`) + Enter into 3
 * copies evenly dividing the swept angle. The gesture stays "hot" (idle, no
 * new action begun) so a different count can be re-entered. Object/group/
 * instance sources go through the kernel's `duplicate_selection_array`,
 * which composes the rotation affine CUMULATIVELY (N copies of one
 * committed rotation land at θ, 2θ, …, Nθ about the same pivot/axis) and is
 * ONE history entry regardless of N. Sketch sources have no such kernel
 * primitive, so the array builds the N cumulative affines itself and
 * replays them into `duplicateSketchSelectionByAffineArray`. However many
 * kernel edits that takes (a draft per plane, one `copy_sketch_islands` per
 * out-of-plane rep, the object array), the whole array lands as ONE history
 * entry (a history bracket), so retracting a hot array for re-resolution is
 * always exactly one undo, mixed or sketch-only or pure object alike. This is MoveTool's array machinery
 * (`editArrayBuffer`/`parseArraySpec`, the history-generation guard on the
 * retracting undo) — see MoveTool's doc comment for the shared reasoning.
 *
 * Guides: a selected construction guide (`setGuideTarget`) rotates the same
 * way — preview, axis locks, typed and retyped angles — committing one
 * `transform_guide`; copy mode and its ×N / /N array place copies through
 * one `duplicate_guide_array`, the step rotation composed per copy (a fan
 * of guides about the pivot). With nothing selected, a guide under the
 * pivot click is taken for the gesture only (guideTarget.ts). Unlike Move,
 * a selected guide is kept: the pivot click may land on another guide, so
 * a guide rotates about a point on another one, as in SketchUp.
 *
 * Guides selected with nodes, or several guides alone, are carried instead
 * (`setCarriedGuides`, MoveTool's idiom): they preview and rotate with the
 * nodes in the same undo step (`transform_mixed_selection`), and a copy or
 * an ×N / /N array copies them beside the nodes
 * (`duplicate_mixed_selection_array`), every copy joining the new
 * selection. With guides alone the click is their pivot.
 *
 * The rotation plane is the plane through the pivot whose normal is the
 * effective axis. Once an axis LOCK is engaged (Shift or an arrow key) and a
 * pivot exists, `snapConstraint()` feeds that plane to the snap resolver
 * (`types.ts`/`snapService.ts`), so every subsequent click and the live sweep
 * only ever see in-plane candidates (or the plane-intersection fallback) —
 * the reference arm and the swept target are always exactly what the cursor
 * confirmed, never a free-3D point that merely projects near it. Unlocked
 * rotation has no plane to offer (the axis is still just inferred, and may
 * change every hover) and stays fully unconstrained, using ray/plane
 * intersection for the live sweep as before.
 *
 * If nothing is selected, the first click auto-selects whatever is under the
 * cursor (via the Viewport-injected selection acquirer) and starts the
 * rotation on it in the same gesture; only a click over empty space shows a
 * hint toast and stays idle.
 */

import { formatNumber } from '../i18n/format'
import { formatReadoutNumber } from '../settings/decimalMark'
import { plural, t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { ClickAcquire, Tool, Snap, EditContext, OnMeasurement, BlockedEntry } from './types'
import { displayedAngleDeg } from './displayedValue'
import { editContextEq } from './types'
import type { Ray } from '../viewport/math'
import { applyAffine3x4, transformNormalThroughPose } from '../viewport/geoHelpers'
import {
  screenConstantWorldHalf,
  screenConstantWorldHalfFromWorldPerPixel,
  tanHalfFovRad,
  legacyScreenConstantToPixels,
  LEGACY_REFERENCE_FOV_DEG,
  LEGACY_REFERENCE_VIEWPORT_HEIGHT_PX,
} from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import { getDrawingAxes } from './drawingAxes'
import {
  rotateAboutPivotAxis,
  composeAffine,
  type Affine,
  rotationAxisAffine,
  signedAngleAboutAxis,
  snapAngleDeg,
  affineToFloat64,
  projectOntoPlane,
  planeBasis,
  normalize3,
} from './transformMath'
import { rayPlaneIntersect } from '../viewport/geoHelpers'
import { parseKernelErrorCode, kernelErrorMessage, friendlyErrorText } from '../kernelErrors'
import { clearPreview } from './transformPreview'
import { leaveBehind } from '../lock/lockGate'
import { MAKING_TOL } from './tolerance'
import { cueColors } from './FollowMeTool'
import { LandedSelection } from './landedSelection'
import { lockedLine } from './lockedLine'
import {
  commitSelectionTransform,
  buildSelectionPreview,
  dropRidingDrafts,
  copyOwnersAndDrawing,
  StretchGhost,
} from './transformSelection'
import { surfaceSketchTransformReports } from './draftCommit'
import {
  arrowToAxis,
  editArrayBuffer,
  editNumericBuffer,
  parseArraySpec,
} from './moveInput'
import { angleReadout, cantReadEntry, isEntryKey, isNumericInputKey, noteTypedAttempt, openEntryClass, parseAngle, typedEntryBlocked, typeInto, type EntryBox, type EntryClass, shownList } from './typedEntry'
import { gestureTargetsGone } from './MoveTool'
import { targetStamp } from './targetStamp'
import { EndedEntry, RetypeWindow, isTypedEntryKey } from './retypeWindow'
import { buildGuidePreview, withGuidePreviews } from './guidePreview'
import { GuideTarget, type OnGuideCommit } from './guideTarget'
import { axisColorForDirection, axisColorsForTheme } from '../viewport/axisColors'
import { getResolvedTheme } from '../settings/theme'
import type { NodeRef } from '../panels/treeModel'
import { isSketchScopedKind, nodeKindToNumber, nodeRefFromJs } from '../panels/treeModel'
import { isMac, COPY_MODIFIER_LABEL } from '../platform'
import { nextCopyState, linkedFor, type CopyState, type OnCopyModeChange } from './copyMode'
import { getCopiesLinked } from '../settings/editing'
import { parseLinkedResult, type LinkedWrapRef } from '../viewport/linkedWraps'
import { DashedLink } from './dashedLink'
import { parallelAngle, type ReferenceEdge, type ReferenceEdgeGesture } from './referenceEdge'
import { isFreeSnap } from './shiftHold'

/** A rotation or copy landed on `nodes`, and on `guides` when guides were
 *  carried (the rotated ones, or their copies); both become the selection. */
export type OnRotateCommit = (nodes: NodeRef[], guides: readonly bigint[]) => void
export type OnToast = (message: string, code?: string) => void
export type { OnCopyModeChange } from './copyMode'

type Vec3 = [number, number, number]

/** The refusal, minted in the "Code: detail" form every refusal takes, so
 *  its copy comes from the one table (`kernelErrors.ts`) and the ledger's
 *  scrape finds the code here. Never thrown: the state prevents the click. */
function refOnAxisRefusal(): Error {
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal code and log detail, not copy
  return new Error('RotateStartOnAxis: the start point lies on the rotation axis')
}

type Stage =
  | { kind: 'idle' }
  | {
      kind: 'pivot'
      nodes: NodeRef[]
      /** The construction guide being rotated instead of `nodes` (then empty). */
      guide: bigint | null
      /** The guides carried with `nodes` (`setCarriedGuides`). */
      guides: bigint[]
      pivot: Vec3
      /** Rotation axis captured at the pivot click (unit). Overridable by a
       * later Shift/arrow lock via `lockedNormal`. */
      axis: Vec3
    }
  | {
      kind: 'ref'
      nodes: NodeRef[]
      guide: bigint | null
      guides: bigint[]
      pivot: Vec3
      axis: Vec3
      /** The 3D reference point (2nd click); the baseline (0°) arm is this
       * point projected into the rotation plane. */
      refPoint: Vec3
      previewMesh: THREE.Object3D | null
      /** The cursor of the last move was on a snap, not free: a Shift press
       * holds the angle there. */
      onPoint?: boolean
      /** Last computed delta (radians, snapped) — held steady when the cursor
       * ray is parallel to the rotation plane. */
      lastDelta: number
      /** `lastDelta` is the reference edge's parallel angle: a click takes
       *  it as it is, not as the readout rounds it. */
      parallel?: boolean
    }

const SNAP_DEG = 15
// oxlint-disable-next-line lingui/no-unlocalized-strings -- axis letters are universal symbols, not copy
const AXIS_LABEL: Record<0 | 1 | 2, string> = { 0: 'X', 1: 'Y', 2: 'Z' }
/** Default axis: world +Z, the ground plane's normal (a blue protractor). */
const WORLD_UP: Vec3 = [0, 0, 1]
/** Neutral (off-axis) ring color — matches Slice/Protractor's neutral plane. */
const NEUTRAL_PREVIEW_COLOR = 0x9933cc
/** Dim color for the baseline (0°) arm, so the colored swept arm reads against it. */
const BASELINE_ARM_COLOR = 0x888888
/** Axis-color tolerance: within ~2° of a world axis, expressed as cos(θ). */
const AXIS_SNAP_TOL_DOT = Math.cos((2 * Math.PI) / 180)
/** Local radius the ring/arm geometry is built at; the group is scaled to keep
 * it a constant on-screen size (see DISK_SCREEN_PX / updateDiskScale). */
const DISK_UNIT_RADIUS = 1.0
/** Sample count for the protractor ring. */
const DISK_SEGMENTS = 64
/** Length of the locked-axis normal tick, as a fraction of the unit radius. */
const DISK_TICK_LENGTH = DISK_UNIT_RADIUS * 0.5
/**
 * Screen-constant disk radius in pixels, fed to `screenConstantWorldHalf`
 * (`viewport/math.ts`) every frame in `updateDiskScale` — replaces a former
 * `worldRadius = DISK_SCREEN_K * cameraDistance` constant (K = 0.06) that
 * baked `tan(fov/2)/viewportHeight` into a single number and so drifted
 * whenever the fov changed or the viewport was resized. `legacyScreenConstantToPixels`
 * converts that old K, evaluated at the app's reference fov/viewport, into an
 * equivalent pixel size — unchanged from before at that baseline, and now
 * ACTUALLY constant everywhere else too. ~104px sizes the protractor to
 * roughly the Slicer's section-plane gizmo (same source K).
 */
const DISK_SCREEN_PX = legacyScreenConstantToPixels(0.06, LEGACY_REFERENCE_FOV_DEG, LEGACY_REFERENCE_VIEWPORT_HEIGHT_PX)

interface Spoke {
  dir: Vec3
  color: number
}

/**
 * The rotation (or rotated copy) just committed, kept in a `RetypeWindow`
 * (retypeWindow.ts) so an angle typed AFTER the commit redoes it — about
 * the same pivot and axis, in the committed direction for a positive value
 * and the opposite for a negative one. `copy` is the copy toggle in force
 * at the commit. Lives beside the ×N / /N array window exactly as in
 * MoveTool: one idle buffer, routed by what it parses as.
 */
type RetypeSpec = { nodes: NodeRef[]; guide: bigint | null; guides: bigint[]; pivot: Vec3; axis: Vec3; theta: number; copyState: CopyState; linked: boolean; zeroed?: boolean }

/** The array window's keys (Q1): the digits, `-`, `.`, and the `x`, `X`, `*`
 *  and `/` tokens. Rotate's array buffer takes no comma (Move's does). */
const isArrayToken = (k: string): boolean => k === 'x' || k === 'X' || k === '*' || k === '/'
const isArrayKey = (k: string): boolean => isTypedEntryKey(k) || isArrayToken(k)

/** What an array resolve placed: node copies with the carried guides'
 *  copies, or a lone guide's (the last one). */
type ArrayLanding = { nodes: NodeRef[]; guides: bigint[] } | { guide: bigint }

/** A node copy's kernel result: the node copies and the carried guides'. */
type CopyResult = { nodes: NodeRef[]; guides: bigint[] }

export class RotateTool implements Tool {
  readonly name = 'Rotate'
  /** Click-drag-release works as well as click-click (Tool.dragCommits). */
  readonly dragCommits = true

  /** Hover highlight (types.ts `ClickAcquire`), mirroring `onPointerDown`'s
   * idle branch: with nothing selected a click takes the guide under it,
   * else the node under it. A selected guide rotates about wherever the
   * click lands, another guide included — nothing to highlight. */
  clickAcquire(): ClickAcquire | null {
    if (this.stage.kind !== 'idle' || this.selection.length > 0 || this.guides.selected !== null || this.carriedGuides.length > 0) return null
    const guides = this.guides.canAcquire
    const nodes = this.acquireSelection !== null
    return guides || nodes ? { guides, nodes } : null
  }

  /** A start point under the cursor that lies on the rotation axis sets no
   *  angle: the click waits. Null when nothing blocks. */
  private refOnAxis = false
  /** The point last hovered while choosing the first point. */
  private refHover: Vec3 | null = null
  blockedReason(): string | null {
    return this.stage.kind === 'pivot' && this.refOnAxis ? friendlyErrorText(refOnAxisRefusal()) : null
  }

  /** Beside the cursor: the reason while it blocks the click, or "Locked"
   *  when everything selected is. */
  hoverHint(): string | null {
    const blocked = this.blockedReason()
    if (blocked !== null) return blocked
    if (this.stage.kind !== 'idle' || this.guides.selected !== null) return null
    return lockedLine(this.wasmScene, this.selection, false)
  }

  /** Live status-bar guidance for the current stage (see Tool.statusHint). */
  statusHint(): string {
    const blocked = this.blockedReason()
    if (blocked !== null) return blocked
    const kind = this._copyKindLabel()
    const next = this._cycleNextLabel()
    if (this.stage.kind === 'idle') {
      const moved = this._selectionMoved()
      if (this.retype.isOpen && !moved) {
        return this.arrayHot !== null
          ? t`Type an exact angle to redo the copy you just made, or 3x / 3/ for an array — Enter applies.`
          : t`Type an exact angle to redo the rotation you just made — or click to set the center of another.`
      }
      if (this.arrayHot !== null && !moved) {
        return t`Type 3x to make 3 copies, or 3/ to divide the angle — Enter applies.`
      }
      if (this.selection.length === 0 && this.guides.selected === null && this.carriedGuides.length === 0) {
        return t`Click the object you want to rotate.`
      }
      return this.copyState !== 'off'
        ? t`${kind} is on — click to set the center of rotation. Tap ${COPY_MODIFIER_LABEL} to ${next}.`
        : t`Click to set the center of rotation. The protractor tilts to the face or edge under the cursor — Shift locks that axis, or press → / ← / ↑ to lock X / Y / Z (needed to tip a cylinder onto its side).`
    }
    if (this.stage.kind === 'pivot') {
      return this.copyState !== 'off'
        ? t`Click a start point for the angle. Shift or → / ← / ↑ lock the rotation axis. Tap ${COPY_MODIFIER_LABEL} to ${next}.`
        : t`Click a start point for the angle. Shift or → / ← / ↑ lock the rotation axis.`
    }
    return this.copyState !== 'off'
      ? t`Move to set the angle (snaps to 15°), or type exact degrees, then click to place the copy. Shift or → / ← / ↑ lock the axis. Tap ${COPY_MODIFIER_LABEL} to ${next}.`
      : t`Move to set the angle (snaps to 15°), or type exact degrees, then click. Shift or → / ← / ↑ lock the axis.`
  }

  private stage: Stage = { kind: 'idle' }

  /** The reference edge caught during this rotation (`referenceEdge.ts`):
   *  the sweep snaps where the turned arm runs parallel to it. */
  private refEdge: ReferenceEdge | null = null
  /** The sweep angle Shift is holding, or null. */
  private heldAngle: number | null = null
  /** Whether `lockedNormal` was set by Shift rather than an arrow. */
  private shiftLocked = false
  /** Shift is down: only its first keydown may latch an angle, not the
   *  autorepeats of a press that toggled the axis lock. */
  private shiftDown = false

  typedEntry(): string {
    return this.typed
  }

  /** The box the open buffer is read by: an array spec only in the idle
   *  window of a hot copy, once it holds an x or a slash, else an angle. */
  private _entryBox(): EntryBox {
    const array = this.stage.kind === 'idle' && this.arrayHot !== null && /[x/]/.test(this.typed)
    return array ? 'array' : 'angle'
  }

  typedEntryClass(): EntryClass | null {
    return openEntryClass(this.typed, this._entryBox())
  }

  /** Report the typed buffer again, red when it cannot be read (ruling 6). */
  showTypedEntry(): void {
    if (this.stage.kind === 'idle') this._reportIdle()
    else this._reportTyped()
  }

  shiftLockEngaged(): boolean {
    return this.stage.kind === 'ref' && (this.heldAngle !== null || (this.shiftLocked && this.lockedNormal !== null) || this._releasedByShift())
  }

  /** Whether the Shift press now down released a lock, which typing under it
   *  puts back (`_relockForTypedKey`). */
  private _releasedByShift(): boolean {
    return this.shiftDown && this.lockedNormal === null && this.lockBeforeShift != null
  }

  /** Shift pressed over the reference edge's parallel angle, or with the
   *  cursor on a snap, holds the angle shown until released (`onKey` leaves
   *  the axis lock alone for that press). */
  setShiftHeld(held: boolean): void {
    const pressed = held && !this.shiftDown
    this.shiftDown = held
    if (!held) this.heldAngle = null
    else if (pressed && this._showsAngle()) this.heldAngle ??= (this.stage as { lastDelta: number }).lastDelta
  }

  /** Whether the sweep shows an angle of its own for Shift to hold. */
  private _showsAngle(): boolean {
    return this.stage.kind === 'ref' && (this.stage.parallel === true || this.stage.onPoint === true)
  }

  /** A rotation under way can catch a reference edge; it snaps the angle
   *  itself (`parallelAngle`), so it offers no anchor. */
  referenceEdgeGesture(): ReferenceEdgeGesture | null {
    return this.stage.kind === 'idle' ? null : {}
  }

  /** An edge along the rotation axis has no direction to turn parallel to. */
  canSnapToEdge(dir: [number, number, number]): boolean {
    const [x, y, z] = this._effectiveAxis()
    return Math.hypot(dir[1] * z - dir[2] * y, dir[2] * x - dir[0] * z, dir[0] * y - dir[1] * x) > 1e-9
  }

  setReferenceEdge(ref: ReferenceEdge | null): void {
    this.refEdge = ref
  }
  private preview: THREE.Group
  private wasmScene: WasmScene
  private onCommit: OnRotateCommit
  private onToast: OnToast
  private onMeasurementCb: OnMeasurement
  private selection: NodeRef[] = []
  private objectsGroup: THREE.Group | null = null
  private instanceGroupGetter: ((id: bigint) => THREE.Group | null) | null = null

  /** Auto-select fallback, injected by the Viewport (see MoveTool's). */
  private acquireSelection: ((ray: Ray) => NodeRef[] | null) | null = null
  setSelectionAcquirer(
    acquire: ((ray: Ray) => NodeRef[] | null) | null,
    release: (() => void) | null = null,
  ): void {
    this.acquireSelection = acquire
    this.releaseSelection = release
  }
  /** Empties the app selection again once a gesture on click-taken nodes is
   *  over (MoveTool's `acquireSelection` doc: SketchUp's pre-highlight
   *  rule, copies and arrays included). */
  private releaseSelection: (() => void) | null = null
  /** The gesture's nodes were taken by its click (`acquireSelection`). */
  private nodesAcquired = false

  /** A gesture on click-taken nodes ended (landed, cancelled, or refused):
   *  give the selection back to empty, what it was before the click. */
  private _releaseAcquiredNodes(): void {
    if (!this.nodesAcquired) return
    this.nodesAcquired = false
    this.selection = []
    this.releaseSelection?.()
  }

  /** A transform or copy landed (moved nodes, copies, an ×N / /N array, a
   *  retyped value): click-taken nodes were selected for the gesture only,
   *  so the selection empties again, copies included — SketchUp's rule.
   *  The flag stays set while the post-commit windows are open, since a
   *  retype or an array re-lands on the same click-taken source. */
  private _landedOnAcquired(): void {
    if (!this.nodesAcquired) return
    this.selection = []
    this.releaseSelection?.()
  }

  /** The current editing context (component-edit-parity.md phase A1). When
   *  it's an INSTANCE, selected members commit through `transform_def_member`
   *  instead of the world `transform_selection` (phase A2) — see
   *  `commitSelectionTransform`'s doc. */
  private _editContext: EditContext = { kind: 'top' }
  setEditContext(ctx: EditContext): void {
    if (editContextEq(ctx, this._editContext)) return
    this._editContext = ctx
    this.cancel()
  }
  private get _activeInstance(): bigint | null {
    return this._editContext.kind === 'instance' ? this._editContext.id : null
  }
  /** Keep the cached targets in step with the app selection (Tool.
   * setSelection; see MoveTool) — the next gesture starts from live
   * handles after an undo/redo prune. */
  setSelection(nodes: NodeRef[]): void {
    this.selection = nodes
    this.landedSel.push()
    // Something else selected between gestures: no longer ours to release.
    if (this.stage.kind === 'idle' && nodes.length > 0) this.nodesAcquired = false
  }

  /** The construction guide this tool acts on instead of nodes (see
   *  guideTarget.ts). */
  private readonly guides = new GuideTarget()
  /** The app's selected guide, pushed by the Viewport like `setSelection`. */
  setGuideTarget(guide: bigint | null): void {
    this.guides.selected = guide
    this.landedSel.push()
  }
  /** The guides carried with the node selection: every selected guide when
   *  nodes are selected too, or when several guides are (never the lone
   *  guide `setGuideTarget` names). */
  private carriedGuides: bigint[] = []
  /** Pushed by the Viewport like `setSelection`; an in-flight gesture keeps
   *  the guides it started with. */
  setCarriedGuides(guides: readonly bigint[]): void {
    this.carriedGuides = [...guides]
    this.landedSel.push()
  }
  private _guidesNow(): bigint[] {
    return this.guides.selected === null ? this.carriedGuides : [this.guides.selected, ...this.carriedGuides]
  }
  /** A commit landed, leaving `this.selection` and the guides as they are. */
  private _noteLanded(): void {
    this.tapped = null
    this.landedSel.landed(this.selection, this._guidesNow())
  }
  private _selectionMoved(): boolean {
    return this.landedSel.changed(this.selection, this._guidesNow())
  }
  /** The Viewport's guide click pick and post-commit refresh. */
  setGuideHooks(acquire: ((ray: Ray) => bigint | null) | null, onCommit: OnGuideCommit): void {
    this.guides.setHooks(acquire, onCommit)
  }

  /** Axis locked by Shift/arrow (unit). Overrides inference; null = infer. */
  private lockedNormal: Vec3 | null = null
  /** The lock as it was before the latest Shift press. */
  private lockBeforeShift: Vec3 | null | undefined
  /** Axis inferred from the hovered face/edge (idle only). Null before the
   * first move. */
  private candidateNormal: Vec3 | null = null
  /** Last snapped cursor point, so the idle protractor can be re-centered after
   * a lock-key change that didn't come with a pointer move. */
  private lastSnapPoint: Vec3 | null = null
  /** The protractor widget (ring + optional lock tick + optional arms). */
  private previewDisk: THREE.Group | null = null
  /** SketchUp's dashed line from the center to the first point: to the
   * cursor while the first point is being chosen, then held at that point
   * through the sweep (`_setRefLink`). Null when not shown. */
  private refLink: DashedLink | null = null
  /** VCB buffer — raw string being typed by the user. */
  private typed: string = ''
  /** The ghost of the lines that stretch with the selected ones. */
  private stretch: StretchGhost | null = null

  /** Durable copy toggle (tap Option on macOS, Ctrl elsewhere — see
   *  `toggleCopyMode`) — while true, commits duplicate. */
  private copyState: CopyState = 'off'
  /** Whether a copy commits right now (any state but plain Rotate). */
  private get copyMode(): boolean {
    return this.copyState !== 'off'
  }
  /** Notifies the Viewport when the durable copy toggle flips (cursor badge). */
  private onCopyModeChange: OnCopyModeChange
  /**
   * The just-committed copy gesture, kept "hot" for an ×N / /N array
   * refinement — MoveTool's identical idiom (see its doc comment for the
   * history-generation reasoning), adapted to a rotation: `copySources` are
   * the ORIGINAL duplicable object/group/instance nodes, `sketchSources` the
   * ORIGINAL duplicable sketch nodes (each kind arrays through a different
   * primitive — see the class doc comment), `pivot`/`axis`/`theta` the
   * committed rotation, and `historyGen` the document's history generation
   * right after the commit/resolve (the "still on top of the undo stack"
   * guard). Every commit/resolve is exactly ONE history entry (a gesture that
   * spans several kernel edits runs in a history bracket), so
   * `_resolveArray` retracts one step before reissuing at a new count.
   */
  private arrayHot: {
    copySources: NodeRef[]
    sketchSources: NodeRef[]
    /** The ORIGINAL guide (`duplicate_guide_array`), when a guide was copied. */
    guide: bigint | null
    /** The ORIGINAL carried guides, copied beside `copySources`. */
    guides: bigint[]
    pivot: Vec3
    axis: Vec3
    theta: number
    historyGen: string
    /** Whether the copy this window follows was linked; the array repeats it. */
    linked: boolean
    /** False when the copy (or the last array) recorded no history step, as
     *  when it lands on drawing already there: nothing to retract. */
    recorded: boolean
    /** The copy state the copy was made under, re-armed on the retype window. */
    copyState: CopyState
  } | null = null
  /** Array-copy VCB buffer ("x3" / "/3"), live only while `arrayHot` is set. */
  private arrayTyped: string = ''
  /** The ended state of the array window (a copy arms both windows; when they
   *  end, this is the one that shows and takes keys). */
  private readonly endedArray = new EndedEntry({ opener: isArrayKey, buffer: isArrayKey })
  /** True when the window that ended was the array window (D35). */
  private endedAsArray = false
  /** The text of the ended buffer, as last shown (non-empty only when ended). */
  private _endedText = ''

  /** The ×N / /N spec the array window last resolved, or null while the hot
   *  copy is still a single copy — an angle typed afterwards re-spaces the
   *  whole array (see `_relayArray`). */
  private arrayLast: { mode: 'multiply' | 'divide'; count: number } | null = null
  /** The rotation/copy just committed, redoable at a typed angle until the
   *  next pointer action, Escape, tool switch, or other document mutation
   *  (see `RetypeSpec` and retypeWindow.ts). */
  private readonly retype: RetypeWindow<RetypeSpec>
  /** What the latest commit left selected: a typed angle stops once the
   *  selection is something else. */
  private readonly landedSel = new LandedSelection()
  /** The copy state tapped to since the commit the open window would redo,
   *  which the typed angle then redoes it in; null when not tapped. */
  private tapped: CopyState | null = null
  /**
   * Commit callback for an ×N / /N array re-resolve. Unlike `onCommit`'s
   * targeted refresh, this must trigger a FULL scene refresh — see
   * MoveTool's `onArrayCommit` doc. Defaults to `onCommit` for tests/callers
   * that don't care.
   */
  private onArrayCommit: OnRotateCommit

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    objectsGroup: THREE.Group | null,
    selection: NodeRef[],
    onCommit: OnRotateCommit,
    onToast: OnToast,
    instanceGroupGetter: ((id: bigint) => THREE.Group | null) | null = null,
    onMeasurement: OnMeasurement = () => { /* no-op */ },
    onCopyModeChange: OnCopyModeChange = () => { /* no-op */ },
    onArrayCommit: OnRotateCommit | null = null,
  ) {
    this.wasmScene = wasmScene
    this.preview = previewGroup
    this.objectsGroup = objectsGroup
    this.selection = selection
    this.onCommit = onCommit
    this.onToast = onToast
    this.instanceGroupGetter = instanceGroupGetter
    this.onMeasurementCb = onMeasurement
    // A re-commit may record nothing (a copy onto drawing already there);
    // the window then holds zero entries (`holds`).
    this.retype = new RetypeWindow(wasmScene, {}, true)
    this.onCopyModeChange = onCopyModeChange
    this.onArrayCommit = onArrayCommit ?? onCommit
  }

  /** The loose nodes the latest linked copy wrapped as sets; a wrap removes
   *  a world node, so the host needs a full refresh rather than a targeted one. */
  private linkedWraps: readonly LinkedWrapRef[] = []
  /** While a retype redoes a copy: the kind that copy was, whatever the preference says now. */
  private retypeLinked: boolean | null = null
  /** The copy state a typed value would redo or apply: the one the open retype window holds, else the current one. */
  private _shownCopyState(): CopyState {
    return this.retype.isOpen && this.retype.spec !== null ? (this.tapped ?? this.retype.spec.copyState) : this.copyState
  }
  /** The current copy state, for the host to badge the cursor when the preference changes mid-gesture. */
  currentCopyState(): CopyState {
    return this.copyState
  }
  /** Hand over (and forget) the wraps the latest copy made. */
  takeLinkedWraps(): readonly LinkedWrapRef[] {
    const w = this.linkedWraps
    this.linkedWraps = []
    return w
  }

  /** What a copy made right now is called: "Copy" for the preferred kind,
   *  "Linked copy" or "Independent copy" when the tap chose the other one. */
  private _copyKindLabel(state: CopyState = this.copyState): string {
    if (state === 'alternate') {
      return getCopiesLinked() ? t`Independent copy` : t`Linked copy`
    }
    return t`Copy`
  }

  /** What the next tap of the copy key switches to, as an action phrase. */
  private _cycleNextLabel(): string {
    if (this.copyState === 'primary') {
      return getCopiesLinked() ? t`make an independent copy` : t`make a linked copy`
    }
    return t`rotate instead`
  }

  /**
   * Flip the durable copy toggle. Called from `onKey`'s bare Option/Alt tap
   * on macOS, and — duck-typed by method name — from the Viewport's
   * window-scope Control clean tap on Windows/Linux (see `platform.ts`'s
   * `COPY_MODIFIER_KEY`, and MoveTool's identical method). Advances the copy cycle
   * (Rotate, Copy, the other kind of copy, Rotate), notifies the cursor badge, and refreshes the mid-gesture angle readout
   * so the "Copy · " prefix appears/disappears immediately.
   */
  toggleCopyMode(): void {
    this.copyState = nextCopyState(this.copyState)
    this.onCopyModeChange(this.copyState, linkedFor(this.copyState, getCopiesLinked()))
    // A copy takes the selected lines alone: nothing stretches.
    if (this.stretch !== null) this.stretch.lines.visible = this.copyState === 'off'
    if (this.stage.kind === 'ref') {
      this._reportAngleOrTyped(this.stage.lastDelta)
    }
    // Tapped after a commit: the typed angle redoes it this way.
    if (this.stage.kind === 'idle' && this.retype.isOpen) this.tapped = this.copyState
  }

  // ── Optional Tool interface extensions ─────────────────────────────────────

  /** The rotate gesture itself, without the post-commit array window that
   *  `capturingInput` also covers (the drag gate, Tool.gestureInFlight). */
  gestureInFlight(): boolean {
    return this.stage.kind !== 'idle'
  }

  capturingInput(): boolean {
    return this.stage.kind === 'pivot' || this.stage.kind === 'ref' || this.arrayHot !== null
  }

  /**
   * Per-key refinement of the capture (see Tool.capturesKey / MoveTool's
   * identical method). Only the REF stage has a live numeric VCB: an angle
   * is meaningless before the reference (0°) click exists, so REF is the one
   * stage that legitimately eats every key, mirroring MoveTool's 'base'
   * stage (whose typed distance is meaningful from the very first click).
   *
   * The PIVOT stage has nothing to type yet — its status hint makes no VCB
   * promise — so tool-switch letters/digits/Space stay live there, exactly
   * how idle-phase axis locking already works before a pivot is placed. But
   * a pivot IS already a mid-gesture commitment: `capturingInput()` reports
   * it as capturing precisely so a stray Delete/Backspace can't destroy the
   * pivoted node out from under the gesture (the Viewport's
   * `isCapturingInput`, which App.tsx's Delete handler consults, prioritizes
   * this per-key answer over `capturingInput()` — see its doc comment — so
   * that broader guard is a dead letter unless PIVOT names the two keys it
   * actually needs to keep here). So PIVOT captures ONLY 'Delete' and
   * 'Backspace' — swallowed with no VCB to feed (a harmless no-op in
   * `onKey`) rather than reaching App's edit-delete and destroying the
   * selection mid-gesture, which would leave the gesture holding a
   * stale node id that throws a confusing error at commit. Every other key
   * (tool-switch letters/digits, Space) still falls through; Shift/Alt/arrow
   * axis-lock keys still reach `onKey` regardless, via the Viewport's
   * uncaptured-key fallback (see its `onKeyDown`).
   *
   * The ARMED ×N / /N window (idle stage, `arrayHot` set) takes only what
   * its buffer needs.
   */
  capturesKey(key: string): boolean {
    if (this.stage.kind === 'ref') return true
    if (this.stage.kind === 'pivot') return key === 'Delete' || key === 'Backspace'
    this._checkRetype()
    if (this.retype.status() === 'ended') return this._endedCaptures(key)
    if (this.arrayHot === null && !this.retype.isOpen) return false
    const arrayKey = key === 'x' || key === 'X' || key === '*' || key === '/'
    if ((key >= '0' && key <= '9') || key === '-' || key === '.' || key === ',') return true
    // The array window's own set, unchanged (see MoveTool.capturesKey).
    if (this.arrayHot !== null && (arrayKey || key === 'Backspace' || key === 'Delete' || key === 'Enter')) return true
    if (this.typed === '') return false
    return key === 'Enter' || key === 'Backspace' || arrayKey || key === '.' || key === ',' || key === '-'
  }

  /** Armed for Escape's purposes while a gesture is live, the array window
   *  is open, or a post-commit angle is being typed. */
  hasArmedGesture(): boolean {
    return this.stage.kind !== 'idle' || this.arrayHot !== null || this.typed !== '' || this._endedText !== ''
  }

  /** Quietly close the retype window and clear its entry (a pointer press, a
   *  tool switch). The host uses `endRetype` for Undo, Redo and deletes. */
  disarmRetype(): void {
    this.retype.close()
    this._closeEnded()
    if (this.stage.kind === 'idle' && this.typed !== '') {
      this.typed = ''
      this.onMeasurementCb('')
    }
  }


  /**
   * Cleanly close the armed ×N / /N window without resolving it — see
   * MoveTool.disarmArray for the full reasoning (called by the Viewport
   * before an explicit delete/undo/redo command).
   */
  disarmArray(): void {
    // An explicit document command ends the retype window too (D38), so the
    // array window goes to its ended state before anything closes it.
    this.endRetype()
    if (this.arrayHot === null && this.arrayTyped === '') return
    this.arrayHot = null
    this.arrayTyped = ''
    this.onMeasurementCb('')
  }

  /**
   * Constrain snapping to the rotation plane once an axis LOCK (Shift or an
   * arrow key) is engaged and a pivot exists (stage `pivot` or `ref`) — the
   * plane through the pivot perpendicular to the locked axis. This is what
   * makes the reference arm and the live sweep target land exactly where the
   * cursor's cue shows, instead of a free-3D snap that only *projects* near
   * it. Deliberately keyed on `lockedNormal`, not `_effectiveAxis()`: an
   * INFERRED axis (idle, or pivot/ref with no lock) can still change on
   * every hover, so constraining to it would be constraining to a plane that
   * is about to move — idle picking the pivot and unlocked rotation both
   * stay fully unconstrained, matching prior behavior.
   */
  snapConstraint(): { constraintPlane: { point: [number, number, number]; normal: [number, number, number] } } | null {
    if (this.lockedNormal === null) return null
    if (this.stage.kind !== 'pivot' && this.stage.kind !== 'ref') return null
    return { constraintPlane: { point: this.stage.pivot, normal: this.lockedNormal } }
  }

  /**
   * Keep the protractor a constant on-screen size regardless of camera
   * distance, fov/zoom, or viewport resize — called from the Viewport render
   * loop every frame (feature-detected via `'updateDiskScale' in tool`),
   * passing the camera's own position (for the per-disk distance) and a
   * `worldPerPixel` callback derived from the active `CameraRig` (see
   * `ScaleTool.updateGripScale`'s doc comment for the shared derivation).
   * Projection-agnostic: `worldPerPixel` already resolves the perspective vs.
   * parallel distinction (docs/design/camera.md §1), so this never needs an
   * `instanceof PerspectiveCamera` guard — a former guard here silently hid
   * the protractor under parallel projection, exactly the bug that design
   * closes. No-op when no disk is shown.
   */
  updateDiskScale(camera: THREE.Camera, worldPerPixel: (dist: number) => number): void {
    this.refLink?.fitDash(camera, worldPerPixel)
    if (this.previewDisk === null) return
    const dist = camera.position.distanceTo(this.previewDisk.position)
    const scale = screenConstantWorldHalfFromWorldPerPixel(DISK_SCREEN_PX, worldPerPixel(dist))
    this.previewDisk.scale.setScalar(scale)
  }

  // ── Tool interface ──────────────────────────────────────────────────────────

  onPointerMove(snap: Snap | null, ray: Ray): void {
    if (this.stage.kind === 'ref') {
      const { pivot, previewMesh } = this.stage
      const axis = this._effectiveAxis()
      // Locked: `snapConstraint()` fed the resolver our rotation plane, so
      // `snap` is either an in-plane kernel candidate or the resolver's own
      // ray∩plane fallback (`snapService.ts`) — consuming it lets the sweep
      // land exactly ON a snapped target (SketchUp parity: "rotate to that
      // vertex"), the 15° soft snap below yielding to a real one. `snap`
      // is null only when the fallback ray∩plane also failed (ray parallel
      // to the plane), matching the unlocked branch's own null case.
      // Unlocked: no constraint plane was offered, so `snap` may be any
      // free 3D point (or unrelated inference); keep the existing pure
      // ray∩plane intersection rather than changing unlocked behavior.
      const cursorPoint = this.lockedNormal !== null
        ? (snap !== null ? ([snap.x, snap.y, snap.z] as Vec3) : null)
        : rayPlaneIntersect(ray.origin, ray.direction, pivot, axis)
      if (cursorPoint === null) {
        // Ray parallel to the rotation plane — hold the previous delta.
        if (previewMesh !== null) this._applyPreviewRotation(previewMesh, pivot, axis, this.stage.lastDelta)
        this._refreshDisk()
        this._reportAngleOrTyped(this.stage.lastDelta)
        return
      }

      const refVec: Vec3 = [
        this.stage.refPoint[0] - pivot[0], this.stage.refPoint[1] - pivot[1], this.stage.refPoint[2] - pivot[2],
      ]
      const cursorVec: Vec3 = [
        cursorPoint[0] - pivot[0], cursorPoint[1] - pivot[1], cursorPoint[2] - pivot[2],
      ]
      const raw = signedAngleAboutAxis(axis[0], axis[1], axis[2], refVec[0], refVec[1], refVec[2], cursorVec[0], cursorVec[1], cursorVec[2])
      // Parallel to the reference edge wins over the 15° steps.
      const parallel = this.heldAngle ?? (this.refEdge === null ? null : parallelAngle(raw, refVec, axis, this.refEdge))
      const delta = parallel ?? snapAngleDeg(raw, SNAP_DEG)
      this.stage.lastDelta = delta
      this.stage.parallel = parallel !== null
      this.stage.onPoint = snap !== null && !isFreeSnap(snap.kind)

      if (previewMesh !== null) this._applyPreviewRotation(previewMesh, pivot, axis, delta)
      this._refreshDisk()
      this._reportAngleOrTyped(delta)
      return
    }

    // idle / pivot: keep the protractor centered under the cursor (idle) or at
    // the pivot (pivot), oriented to the inferred/locked axis.
    if (snap === null) {
      // No point to run the center→first-point line to (a ray parallel to the
      // plane): hide it rather than leave it at the last point it had.
      if (this.refLink !== null) this.refLink.line.visible = false
      this.refOnAxis = false
      return
    }
    if (this.stage.kind === 'idle') {
      this.lastSnapPoint = [snap.x, snap.y, snap.z]
      this.candidateNormal = this._resolveAxis(snap, ray)
    } else {
      // Choosing the first point: the line runs from the center to where
      // the click would put it (`_refPointFor`), so it does not jump there
      // on the click.
      const pivot = this.stage.pivot
      this.refHover = [snap.x, snap.y, snap.z]
      this._showRefHover(pivot, this.refHover)
    }
    this._refreshDisk()
  }

  /**
   * The first (0°) point a click at `rawRef` sets, or null when it lies on
   * the axis through `pivot` (no baseline direction). When locked, the
   * point projected INTO the rotation plane: `snapConstraint()` already
   * asked the resolver to keep the snap in-plane, but this is the
   * defensive/exact form regardless of what the resolved snap actually
   * carried, so the drawn baseline arm passes through precisely the point
   * the cursor confirmed. Unlocked rotation keeps the raw snap.
   */
  private _refPointFor(pivot: Vec3, rawRef: Vec3): Vec3 | null {
    const effAxis = this._effectiveAxis()
    const offset = projectOntoPlane(
      rawRef[0] - pivot[0], rawRef[1] - pivot[1], rawRef[2] - pivot[2],
      effAxis[0], effAxis[1], effAxis[2],
    )
    if (normalize3(offset) === null) return null
    return this.lockedNormal !== null
      ? [pivot[0] + offset[0], pivot[1] + offset[1], pivot[2] + offset[2]]
      : rawRef
  }

  /** The line to where a click at `at` would put the first point, shown
   *  blocked when `at` is on the axis. */
  private _showRefHover(pivot: Vec3, at: Vec3): void {
    const ref = this._refPointFor(pivot, at)
    // On the center itself there is no line yet to show it on.
    this.refOnAxis = ref === null && Math.hypot(at[0] - pivot[0], at[1] - pivot[1], at[2] - pivot[2]) > MAKING_TOL
    this._setRefLink(pivot, ref ?? at, this.refOnAxis ? cueColors().blocked : undefined)
  }

  /** Run the center→first-point dashed line from `pivot` to `to`, creating
   * it on first use (`_resetToIdle` clears it with the rest of the preview). */
  private _setRefLink(pivot: Vec3, to: Vec3, color?: number): void {
    if (this.refLink === null) {
      this.refLink = new DashedLink(() => getDrawingAxes(this.wasmScene))
      this.preview.add(this.refLink.line)
    }
    this.refLink.line.visible = true
    this.refLink.set(pivot, to, color)
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    // Any pointer action ends the retype window — the next rotation begins.
    this.retype.close()
    this._closeEnded()
    if (snap === null) return

    if (this.stage.kind === 'idle') {
      let nodes = this.selection
      const carried = this.carriedGuides
      // No nodes selected: the selected guide rotates, the click setting
      // its pivot wherever it lands (on another guide too); with none
      // selected, a guide under the click is taken for this gesture. With
      // nodes or carried guides selected the click is their pivot.
      const guide = this.guides.start(ray, nodes.length === 0 && carried.length === 0, false)
      this.nodesAcquired = false
      if (nodes.length === 0 && guide === null && carried.length === 0 && this.acquireSelection !== null) {
        // Empty selection: auto-select whatever the click landed on and
        // start the rotation on it in the same gesture.
        const acquired = this.acquireSelection(ray)
        if (acquired !== null && acquired.length > 0) {
          this.selection = acquired
          nodes = acquired
          this.nodesAcquired = true
        }
      }
      if (nodes.length === 0 && guide === null && carried.length === 0) {
        this.onToast(t`Click an object to rotate it`)
        return
      }
      // Locked things are left behind (OW-1); see MoveTool.
      if (guide === null && nodes.length > 0) {
        const go = leaveBehind(this.wasmScene, nodes, this.onToast, { descendants: true })
        if (go === null) {
          this._releaseAcquiredNodes()
          return
        }
        nodes = go
      }
      // Starting a new gesture ends the ×N / /N refinement window.
      this.arrayHot = null
      this.arrayTyped = ''

      const pivot: Vec3 = [snap.x, snap.y, snap.z]
      // Refresh inference from the click snap so the captured axis reflects the
      // exact face/edge under the cursor even if no move preceded this click.
      this.candidateNormal = this._resolveAxis(snap, ray)
      const axis = this._effectiveAxis()
      this.typed = ''
      this.refOnAxis = false
      this.refHover = null
      const held = guide === null ? carried : [...carried, guide]
      const inside = this._activeInstance
      const was = targetStamp(this.wasmScene, nodes, held, inside)
      this._targetsMoved = () => targetStamp(this.wasmScene, nodes, held, inside) !== was
      this.stage = { kind: 'pivot', nodes, guide, guides: carried, pivot, axis }
      this.lastSnapPoint = pivot
      this._refreshDisk()
      this.onMeasurementCb('')
    } else if (this.stage.kind === 'pivot') {
      const { nodes, guide, guides, pivot, axis } = this.stage
      const rawRef: Vec3 = [snap.x, snap.y, snap.z]
      // Ignore a reference that coincides with the pivot, or lies on the axis
      // through it: its projection into the rotation plane is ~zero, which would
      // freeze the sweep at 0° with no feedback. Wait for a usable reference.
      const refPoint = this._refPointFor(pivot, rawRef)
      if (refPoint === null) return
      const previewMesh = guide !== null ? buildGuidePreview(this.wasmScene, guide) : this._buildPreview(nodes, guides)
      if (previewMesh !== null) {
        this.preview.add(previewMesh)
      }
      this.stretch = guide === null ? StretchGhost.of(this.wasmScene, dropRidingDrafts(this.wasmScene, nodes)) : null
      if (this.stretch !== null) {
        this.stretch.lines.visible = this.copyState === 'off'
        this.preview.add(this.stretch.lines)
        this.stretch.update(affineToFloat64(rotateAboutPivotAxis(pivot[0], pivot[1], pivot[2], axis[0], axis[1], axis[2], 0)))
      }
      this.stage = { kind: 'ref', nodes, guide, guides, pivot, axis, refPoint, previewMesh, lastDelta: 0 }
      this._setRefLink(pivot, refPoint)
      this.typed = ''
      this._refreshDisk()
      this.onMeasurementCb(this._decorate('0.0°'))
    } else if (this.stage.kind === 'ref') {
      const { nodes, guide, guides, pivot, lastDelta } = this.stage
      // The sweep is already quantized to 15° steps, so it shows exactly
      // what it commits; re-derive it from the shown degrees the way a
      // typed angle is (`n * PI / 180`) so it is bit-identical to typing it.
      const delta = this.stage.parallel === true
        ? lastDelta
        : (displayedAngleDeg((lastDelta * 180) / Math.PI) * Math.PI) / 180
      const axis = this._effectiveAxis()

      this._resetToIdle()

      if (Math.abs(delta) < 1e-9) {
        // No-op rotation
        this.guides.ended()
        this._releaseAcquiredNodes()
        return
      }

      this._commit(nodes, guide, guides, pivot, axis, delta)
    }
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      this.cancel()
      return
    }

    // ── Durable copy toggle: TAP Option to flip, any stage — macOS only ──
    // A toggle rather than hold-to-copy so an exact angle can be typed
    // afterwards — MoveTool's identical idiom (MoveTool.onKey), including
    // the Windows/Linux Control-clean-tap split: see that tool's onKey
    // comment and `platform.ts`'s `COPY_MODIFIER_KEY` for why the other
    // platforms' toggle is armed/fired entirely from the Viewport instead of
    // this branch.
    if (isMac && ev.key === 'Alt') {
      if (!ev.repeat) {
        ev.preventDefault() // keep the browser's Alt menu-focus behavior out
        this.toggleCopyMode()
      }
      return
    }

    // ── Ended window: typed keys show blocked, Enter does nothing (D39) ──
    // Only what the ended state takes returns here; Shift and the arrows
    // still reach the axis-lock code below.
    if (this.stage.kind === 'idle') {
      this._checkRetype()
      if (this.retype.status() === 'ended' && this._endedCaptures(ev.key)) {
        this._undoShiftForTypedKey(ev)
        this._showEnded(this._endedKey(ev.key))
        return
      }
    }

    // Shift toggles the axis lock (SketchUp inference-lock convention — toggle,
    // not hold, matching Slice/Protractor). Guard autorepeat so a held Shift
    // doesn't flicker the lock on and off.
    if (ev.key === 'Shift') {
      if (this.heldAngle !== null || this._showsAngle()) return
      if (!ev.repeat) {
        this.lockBeforeShift = this.lockedNormal
        this.lockedNormal = this.lockedNormal === null
          ? (normalize3(this._effectiveAxis()) ?? WORLD_UP)
          : null
        this.shiftLocked = this.lockedNormal !== null
        this._afterAxisChange()
      }
      return
    }

    // Arrow keys force-lock a world axis (→ X, ← Y, ↑ Z; ↓ clears the lock and
    // returns to inference). Works from the idle phase on, so a cylinder's spin
    // axis can be set before the center is even placed.
    if (ev.key === 'ArrowRight' || ev.key === 'ArrowLeft' || ev.key === 'ArrowUp' || ev.key === 'ArrowDown') {
      ev.preventDefault()
      const idx = arrowToAxis(ev.key) // → 0/X, ← 1/Y, ↑ 2/Z, ↓ null
      this.lockedNormal = idx === null ? null : this.axisDir(idx)
      this.shiftLocked = false
      this.heldAngle = null // measured about the old axis
      this.lockBeforeShift = undefined // an arrow's lock is deliberate
      this._afterAxisChange()
      return
    }

    // ── Array-copy VCB (×N / /N), while a copy commit is "hot" ──
    // Only intercepts when the window is actually armed — an idle Rotate
    // with no hot window still needs Shift/arrow inference-locking below
    // (unlike MoveTool, which has no idle-phase axis behavior to preserve).
    // Idle: the array window (×N / /N while a copy is "hot") and the retype
    // window (an angle after any commit) share one buffer — see `RetypeSpec`.
    if (this.stage.kind === 'idle' && (this.arrayHot !== null || this.retype.isOpen)) {
      if (ev.key === 'Enter') {
        const buf = this.typed
        const isArray = this.arrayHot !== null && parseArraySpec(buf) !== null
        if (!isArray && parseAngle(buf) === null && /\d/.test(buf)) {
          noteTypedAttempt()
          this._reportIdle(cantReadEntry(buf)) // the entry stays, red, for Backspace to correct
          return
        }
        this.typed = ''
        this.onMeasurementCb('')
        if (this.arrayHot !== null && parseArraySpec(buf) !== null) {
          this.arrayTyped = buf
          this._resolveArray() // re-arms the retype window on the array
          return
        }
        const deg = parseAngle(buf)
        if (deg !== null && this.retype.isOpen) this._retypeAngle(deg, buf)
        return
      }
      // Array tokens: the full grammar while a copy is hot; otherwise an
      // `x3` attempt is kept as typed so Enter stays inert (see MoveTool's
      // `_editIdleBuffer`).
      const multiplyKey = ev.key === 'x' || ev.key === 'X' || ev.key === '*'
      const arrayKey = this.arrayHot !== null
        ? (multiplyKey || ev.key === '/' || /[x/]/.test(this.typed))
        : (multiplyKey || /x/.test(this.typed))
      const edit = (b: string, k: string) => arrayKey ? editArrayBuffer(b, k) : editNumericBuffer(b, k)
      const next = typeInto(this.typed, ev.key, edit)
      this._undoShiftForTypedKey(ev)
      if (next !== this.typed) {
        this.typed = next
        this._reportIdle()
      }
      return
    }

    // Numeric VCB is only meaningful while sweeping (typing an angle).
    if (this.stage.kind !== 'ref') return

    if (ev.key === 'Enter') {
      const n = parseAngle(this.typed)
      if (n === null && this.typed !== '') {
        noteTypedAttempt()
        this.showTypedEntry()
      }
      if (n !== null) {
        // Degrees are unitless — commit directly, no metersFromUnit conversion.
        const theta = (n * Math.PI) / 180
        const { nodes, guide, guides, pivot } = this.stage
        const axis = this._effectiveAxis()
        this._resetToIdle()
        if (Math.abs(theta) > 1e-9) {
          this._commit(nodes, guide, guides, pivot, axis, theta)
        } else {
          this.guides.ended()
          this._releaseAcquiredNodes()
        }
      }
      return
    }

    if (isEntryKey(this.typed, ev.key, isNumericInputKey)) {
      this._relockForTypedKey(ev)
      this.typed = typeInto(this.typed, ev.key, editNumericBuffer)
      this._reportTyped()
    }
  }

  /** A character typed with Shift held (`°`, `*`, a digit on some layouts):
   *  that Shift press was for the entry, not the axis lock. */
  private _undoShiftForTypedKey(ev: KeyboardEvent): void {
    if (!ev.shiftKey || ev.key.length !== 1 || this.lockBeforeShift === undefined) return
    this.lockedNormal = this.lockBeforeShift
    this.lockBeforeShift = undefined
    this._afterAxisChange()
  }

  /** Mid-sweep, a Shift press that released a lock and then typed was for
   *  the entry: the lock goes back. A lock it set stays. */
  private _relockForTypedKey(ev: KeyboardEvent): void {
    if (!ev.shiftKey || ev.key.length !== 1 || this.lockedNormal !== null || this.lockBeforeShift == null) return
    this._undoShiftForTypedKey(ev)
    this.shiftLocked = true
  }

  cancel(): void {
    const live = this.stage.kind !== 'idle'
    this._resetToIdle()
    if (live) {
      this.guides.ended()
      this._releaseAcquiredNodes()
    }
  }

  // ── Private helpers ─────────────────────────────────────────────────────────

  /**
   * Unit direction of drawing axis `axis` (0=red/X, 1=green/Y, 2=blue/Z) in
   * the CURRENT frame (tool-parity design §4 — movable drawing axes). Reads
   * the kernel's live frame every call (cheap — a handful of float reads
   * through `getDrawingAxes`) rather than caching it. Replaces the old
   * world-constant `WORLD_AXIS` lookup table.
   */
  private axisDir(axis: 0 | 1 | 2): Vec3 {
    const f = getDrawingAxes(this.wasmScene)
    return axis === 0 ? f.x : axis === 1 ? f.y : f.z
  }

  /** The effective rotation axis (unit): a Shift/arrow lock wins; otherwise the
   * inferred axis (idle) or the pivot-captured axis (pivot/ref). */
  private _effectiveAxis(): Vec3 {
    if (this.lockedNormal !== null) return this.lockedNormal
    if (this.stage.kind === 'pivot' || this.stage.kind === 'ref') return this.stage.axis
    return this.candidateNormal ?? WORLD_UP
  }

  /**
   * Resolve the rotation axis for a hover/click snap:
   *   1. Snap on a live world-Object face → its unit normal.
   *   2. Snap on an edge/axis with a direction → that direction (spin about it).
   *   3. Otherwise → the face under the cursor ray (so a click on a face's
   *      corner or edge still tilts the protractor to that face), else +Z.
   */
  private _resolveAxis(snap: Snap, ray: Ray): Vec3 {
    if (snap.elementKind === 'face' && snap.object !== undefined && snap.element !== undefined) {
      try {
        const normal = this._faceAxisAsSeen(snap.object, snap.element, snap.instance, [snap.x, snap.y, snap.z])
        if (normal !== null) return normal
      } catch {
        // Not a live face — fall through.
      }
    }
    if (snap.direction !== undefined) {
      const d = normalize3(snap.direction)
      if (d !== null) return d
    }
    return this._pickFaceAxis(ray)
  }

  /**
   * Pick the face under the ray (if any) and return its unit normal. Falls back
   * to world +Z when no face is hit.
   */
  private _pickFaceAxis(ray: Ray): Vec3 {
    let pick: ReturnType<WasmScene['pick_face']> | undefined
    try {
      pick = this.wasmScene.pick_face(
        ray.origin[0], ray.origin[1], ray.origin[2],
        ray.direction[0], ray.direction[1], ray.direction[2],
      )
      if (pick === undefined) return WORLD_UP
      const instance = pick.instance?.()
      let hit: Vec3 = [0, 0, 0]
      if (instance !== undefined) {
        const d = normalize3(ray.direction) ?? [0, 0, 0]
        const depth = pick.depth()
        hit = [ray.origin[0] + d[0] * depth, ray.origin[1] + d[1] * depth, ray.origin[2] + d[2] * depth]
      }
      return this._faceAxisAsSeen(pick.object(), pick.face(), instance, hit) ?? WORLD_UP
    } catch {
      return WORLD_UP
    } finally {
      pick?.free()
    }
  }

  /**
   * The unit normal of a face as it stands on screen. A face reached through a
   * component placement is posed by it; where the definition places the same
   * leaf more than once (nested components), the placement whose face plane
   * holds `hit` is the one meant.
   */
  private _faceAxisAsSeen(object: bigint, face: bigint, instance: bigint | undefined, hit: Vec3): Vec3 | null {
    const n = this.wasmScene.face_normal(object, face)
    const local: Vec3 = [n[0], n[1], n[2]]
    if (instance === undefined) return normalize3(local)
    const pose = this.wasmScene.instance_pose(instance)
    if (pose === undefined) return null
    const leaves = this.wasmScene.instance_expanded_members(instance)
    const locals = this.wasmScene.instance_expanded_local_poses(instance)
    const plane = this.wasmScene.face_plane(object, face)
    let best: { distance: number; normal: Vec3 } | null = null
    for (let i = 0; i < leaves.length; i += 1) {
      if (leaves[i] !== object) continue
      const composed = composeAffine(
        Array.from(locals.slice(i * 12, i * 12 + 12)) as unknown as Affine,
        Array.from(pose) as unknown as Affine,
      )
      const normal = transformNormalThroughPose(composed, local)
      if (normal === null) continue
      const p = applyAffine3x4(composed, [plane[0], plane[1], plane[2]])
      const distance = Math.abs(
        (hit[0] - p[0]) * normal[0] + (hit[1] - p[1]) * normal[1] + (hit[2] - p[2]) * normal[2],
      )
      if (best === null || distance < best.distance) best = { distance, normal }
    }
    return best?.normal ?? null
  }

  /** Rotate an in-plane vector about `axis` by `theta` (radians). */
  private _rotateVec(v: Vec3, axis: Vec3, theta: number): Vec3 {
    const a = rotationAxisAffine(axis[0], axis[1], axis[2], theta)
    return [
      a[0] * v[0] + a[1] * v[1] + a[2] * v[2],
      a[4] * v[0] + a[5] * v[1] + a[6] * v[2],
      a[8] * v[0] + a[9] * v[1] + a[10] * v[2],
    ]
  }

  /** Report the angle, prefixed with an axis tag when the axis is world-aligned. */
  private _reportAngle(deltaRad: number): void {
    const deg = (deltaRad * 180) / Math.PI
    this.onMeasurementCb(this._decorate(`${this._axisTag()}${formatReadoutNumber(deg, { fractionDigits: 1 })}°`))
  }

  /** Report the in-progress typed-angle buffer (with axis tag). */
  private _reportTyped(): void {
    const text = this._decorate(`${this._axisTag()}${angleReadout(this.typed)}`)
    const blocked = typedEntryBlocked(this.typed, this._entryBox())
    if (blocked !== undefined) this.onMeasurementCb(text, { blocked })
    else this.onMeasurementCb(text)
  }

  /** The idle box: the typed readout, red with `blocked` or when the open
   *  entry cannot be read. */
  private _reportIdle(blocked?: BlockedEntry): void {
    const text = this.typed === '' ? '' : /[x/]/.test(this.typed) ? shownList(this.typed.replace('x', '×')) : angleReadout(this.typed)
    const red = blocked ?? typedEntryBlocked(this.typed, this._entryBox())
    if (red !== undefined) this.onMeasurementCb(text, { blocked: red })
    else this.onMeasurementCb(text)
  }

  /** Prefix a "Copy" tag onto the readout while the copy toggle is on —
   * MoveTool's identical `_decorate`. */
  private _decorate(text: string): string {
    const shown = this._shownCopyState()
    if (shown === 'off') return text
    const kind = this._copyKindLabel(shown)
    return t({ comment: 'Measurements box readout while a copy is armed: the kind of copy (Copy, Independent copy, or Linked copy), then the measured value', message: `${kind} · ${text}` })
  }

  /**
   * While the user is mid-type, the typed buffer wins the readout (so it stays
   * visible as they type — the Viewport re-calls onPointerMove right after each
   * keystroke, which would otherwise overwrite it with the live cursor angle).
   */
  private _reportAngleOrTyped(deltaRad: number): void {
    if (this.typed !== '') {
      this._reportTyped()
      return
    }
    this._reportAngle(deltaRad)
  }

  /** "X "/"Y "/"Z " when the effective axis is aligned with the CURRENT
   *  drawing-axes frame (tool-parity §4), else "". */
  private _axisTag(): string {
    const match = axisColorForDirection(
      this._effectiveAxis(), AXIS_SNAP_TOL_DOT, undefined, getDrawingAxes(this.wasmScene),
    )
    return match !== null ? `${AXIS_LABEL[match.axis]} ` : ''
  }

  /** The ghost of `nodes`, with a guide ghost for each carried guide. */
  private _buildPreview(nodes: NodeRef[], guides: readonly bigint[]): THREE.Object3D | null {
    const mesh = nodes.length > 0
      ? buildSelectionPreview(this.wasmScene, this.objectsGroup, this.instanceGroupGetter, nodes, this._activeInstance)
      : null
    return withGuidePreviews(this.wasmScene, mesh, guides)
  }

  /** Redraw the protractor for the current stage/axis. Reads the ghost from the
   * stage (in ref) but does not touch it. */
  private _refreshDisk(): void {
    const normal = normalize3(this._effectiveAxis()) ?? WORLD_UP
    const locked = this.lockedNormal !== null
    const match = axisColorForDirection(
      normal, AXIS_SNAP_TOL_DOT, axisColorsForTheme(getResolvedTheme()), getDrawingAxes(this.wasmScene),
    )
    const color = match !== null ? match.color : NEUTRAL_PREVIEW_COLOR

    let center: Vec3 | null
    const spokes: Spoke[] = []
    if (this.stage.kind === 'ref') {
      center = this.stage.pivot
      const baselineDir = normalize3([
        this.stage.refPoint[0] - this.stage.pivot[0],
        this.stage.refPoint[1] - this.stage.pivot[1],
        this.stage.refPoint[2] - this.stage.pivot[2],
      ])
      const baselineInPlane = baselineDir !== null
        ? normalize3(projectOntoPlane(baselineDir[0], baselineDir[1], baselineDir[2], normal[0], normal[1], normal[2]))
        : null
      if (baselineInPlane !== null) {
        spokes.push({ dir: baselineInPlane, color: BASELINE_ARM_COLOR })
        spokes.push({ dir: this._rotateVec(baselineInPlane, normal, this.stage.lastDelta), color })
      }
    } else if (this.stage.kind === 'pivot') {
      center = this.stage.pivot
    } else {
      center = this.lastSnapPoint
    }
    if (center === null) return
    this._updatePreviewDisk(center, normal, color, locked, spokes)
  }

  /**
   * Redraw the protractor after a Shift/arrow axis change: re-orient the ring
   * and, if a ghost is live (ref stage), re-apply the rotation about the new
   * axis so the ghost tracks the axis change without waiting for a move.
   */
  private _afterAxisChange(): void {
    this._refreshDisk()
    if (this.stage.kind === 'pivot' && this.refHover !== null) this._showRefHover(this.stage.pivot, this.refHover)
    if (this.stage.kind === 'ref' && this.stage.previewMesh !== null) {
      const axis = this._effectiveAxis()
      this._applyPreviewRotation(this.stage.previewMesh, this.stage.pivot, axis, this.stage.lastDelta)
      this._reportAngleOrTyped(this.stage.lastDelta)
    }
  }

  /**
   * Commit the rotation. In copy mode this duplicates instead of
   * transforming — MoveTool's `_commit` copy branch verbatim, adapted to a
   * rotation affine: see the class doc comment for the full reasoning
   * (kernel primitives, undo-step counts, sketch envelope).
   */
  /** True when the kernel accepted the commit (false = refused, toasted).
   *  Opens the retype window on the result — a plain rotation or a copy
   *  (whose array window opens alongside). */
  private _commit(allNodes: NodeRef[], guide: bigint | null, guides: bigint[], pivot: Vec3, axis: Vec3, theta: number): boolean {
    // The commit refreshes the document: that is not another write (D36).
    return this.retype.ownWrite(() => this._commitGesture(allNodes, guide, guides, pivot, axis, theta))
  }

  private _commitGesture(allNodes: NodeRef[], guide: bigint | null, guides: bigint[], pivot: Vec3, axis: Vec3, theta: number): boolean {
    if (guide !== null) return this._commitGuide(guide, pivot, axis, theta)
    try {
      // Drawn shapes on a selected object ride with it (see `dropRidingDrafts`).
      const nodes = dropRidingDrafts(this.wasmScene, allNodes)
      this.arrayLast = null
      const affine = rotateAboutPivotAxis(pivot[0], pivot[1], pivot[2], axis[0], axis[1], axis[2], theta)
      const affineF64 = affineToFloat64(affine)
      const genAtStart = this.wasmScene.history_generation()
      const copyables = nodes.filter(
        (n) => n.kind === 'object' || n.kind === 'group' || n.kind === 'instance',
      )
      const sketchSources = nodes.filter((n) => isSketchScopedKind(n.kind))
      if (this.copyMode && (copyables.length > 0 || sketchSources.length > 0 || guides.length > 0)) {
        // Copy mode: duplicate at the rotated pose instead of rotating. Each
        // copy is the same kind as its source; the copies become the
        // selection so a follow-up rotation chains off them. The whole copy
        // is ONE undo step and atomic (`copyOwnersAndDrawing`): drawn shapes
        // copy through the drafting engine, then all duplicable nodes clone
        // in ONE `duplicate_selection_array` call (count 1).
        const committed: NodeRef[] = []
        let guideCopies: bigint[] = []
        // The preference is read at the moment of the copy.
        const linked = this.retypeLinked ?? linkedFor(this.copyState, getCopiesLinked())
        const genBefore = this.wasmScene.history_generation()
        let recorded = true
        try {
          // A later step of the copy can still refuse and take the guide
          // copies back, so they count only once the whole copy has landed.
          let made: bigint[] = []
          committed.push(
            ...copyOwnersAndDrawing(
              this.wasmScene,
              copyables,
              sketchSources,
              [affineF64],
              () => {
                const copies = this._duplicateArray(copyables, guides, affineF64, 1, linked)
                made = copies.guides
                return copies.nodes
              },
              guides.length > 0,
            ),
          )
          guideCopies = made
          recorded = this.wasmScene.history_generation() !== genBefore
          // The copy gesture is "hot" for an ×N / /N array refinement,
          // whichever kinds duplicated (see the class doc comment).
          this.arrayHot = {
            copySources: copyables,
            sketchSources,
            guide: null,
            guides,
            pivot,
            axis,
            theta,
            historyGen: this.wasmScene.history_generation().toString(),
            linked,
            recorded,
            copyState: this.copyState,
          }
          this.arrayTyped = ''
        } finally {
          if (committed.length > 0 || guideCopies.length > 0) {
            this.selection = committed
            this.carriedGuides = guideCopies
            this.onCommit(committed, guideCopies)
            this._landedOnAcquired()
          }
        }
        surfaceSketchTransformReports((m) => this.onToast(m))
        this._armRetype({ nodes, guide: null, guides, pivot, axis, theta, copyState: this.copyState, linked }, recorded)
        this._noteLanded()
      } else {
        // The whole selection: the planner leaves riding shapes to their
        // owner and hands them back re-found where they landed.
        const committed = commitSelectionTransform(
          this.wasmScene,
          allNodes,
          affineF64,
          this._activeInstance,
          t({ context: 'tool', message: 'Rotate' }),
          guides,
        )
        this.selection = committed
        this.onCommit(committed, guides)
        surfaceSketchTransformReports((m) => this.onToast(m))
        this._landedOnAcquired()
        // A rotation has no copies left to array.
        this.arrayHot = null
        this.arrayTyped = ''
        // Armed with the PRE-commit `nodes`: the window's undo restores the
        // original unit keys (geometry hashes), which the re-resolved
        // `committed` refs of an arranging landing do not name.
        this._armRetype({ nodes: allNodes, guide: null, guides, pivot, axis, theta, copyState: 'off', linked: false },
          this.wasmScene.history_generation() !== genAtStart)
        this._noteLanded()
      }
      return true
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      // A refused first landing ends the gesture. A refused retype does not:
      // the window survives on the landing already made (whose selection was
      // already given back), and a later retype that lands must give it back
      // again, so the click-taken flag stays.
      if (!this.retype.isOpen) this._releaseAcquiredNodes()
      return false
    }
  }

  /** Open the retype window on a commit. One that recorded no history step
   *  is held with no entries, so a retype never undoes earlier work. */
  private _armRetype(spec: RetypeSpec, recorded: boolean): void {
    if (recorded) this.retype.arm(spec)
    else this.retype.armHeld(spec)
  }

  /** `_commit` for a construction guide: one `transform_guide`, or in copy
   *  mode one `duplicate_guide_array` (count 1), hot for an ×N / /N array. */
  private _commitGuide(guide: bigint, pivot: Vec3, axis: Vec3, theta: number): boolean {
    try {
      this.arrayLast = null
      const affineF64 = affineToFloat64(
        rotateAboutPivotAxis(pivot[0], pivot[1], pivot[2], axis[0], axis[1], axis[2], theta),
      )
      if (this.copyMode) {
        const copy = this.wasmScene.duplicate_guide_array(guide, affineF64, 1)[0]
        this.arrayHot = {
          copySources: [],
          sketchSources: [],
          guide,
          guides: [],
          pivot,
          axis,
          theta,
          historyGen: this.wasmScene.history_generation().toString(),
          linked: false,
          recorded: true,
          copyState: this.copyState,
        }
        this.arrayTyped = ''
        this.guides.landed(copy)
        this.retype.arm({ nodes: [], guide, guides: [], pivot, axis, theta, copyState: this.copyState, linked: false })
      } else {
        this.wasmScene.transform_guide(guide, affineF64)
        this.guides.landed(guide)
        this.arrayHot = null
        this.arrayTyped = ''
        this.retype.arm({ nodes: [], guide, guides: [], pivot, axis, theta, copyState: 'off', linked: false })
      }
      this._noteLanded()
      return true
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      return false
    }
  }

  /** Hand an array's copies to the host: node and carried-guide copies
   *  become the selection (none when the click took the source,
   *  `_landedOnAcquired`), a lone guide's last copy lands as guideTarget.ts
   *  says. */
  private _landArray(landed: ArrayLanding): void {
    if ('guide' in landed) {
      this.guides.landed(landed.guide)
    } else {
      this.selection = landed.nodes
      this.carriedGuides = landed.guides
      this.onArrayCommit(landed.nodes, landed.guides)
      surfaceSketchTransformReports((m) => this.onToast(m))
      this._landedOnAcquired()
    }
    this._noteLanded()
  }

  /**
   * Redo the rotation just committed at |`deg`| degrees — the committed
   * direction for a positive value, the opposite for a negative one — about
   * the same pivot and axis, through the shared window.
   */
  private _retypeAngle(deg: number, typedText: string): void {
    const spec = this.retype.spec
    if (spec === null) return
    const theta = (spec.theta < 0 ? -1 : 1) * (deg * Math.PI) / 180
    if (Math.abs(theta) < 1e-9) {
      if (!spec.zeroed) this._takeBack(spec, typedText)
      return
    }
    const copyState = this.tapped ?? spec.copyState
    const linked = copyState === spec.copyState ? spec.linked : linkedFor(copyState, getCopiesLinked())
    const arrayLast = this.arrayLast
    const arrayHot = this.arrayHot
    const arrayed = arrayLast !== null && arrayHot !== null
    const lay = (hot: RetypeSpec, angle: number): boolean =>
      arrayed && hot.copyState !== 'off' ? this._relayArray(hot, angle) : this._commitHot(hot, angle)
    const outcome = this.retype.apply(
      (hot) => lay({ ...hot, copyState, linked }, theta),
      (hot) => {
        // A refused plain rotation has already dropped the array it replaced.
        this.arrayLast = arrayLast
        this.arrayHot = arrayHot
        // Taken back by a typed 0: there is nothing to lay again.
        return hot.zeroed === true || lay(hot, hot.theta)
      },
      (hot) => ({ ...hot, theta, copyState, linked, zeroed: false }),
    )
    if (outcome === 'stale') {
      // Found too late: the window is over and the text goes back (D41).
      this._noteEnded()
      this._carryIntoEnded(typedText)
    } else if (outcome === 'failed') {
      if (this.retype.isOpen) {
        this.arrayLast = arrayLast
        this.arrayHot ??= arrayHot
      }
      this._restampArrayWindow()
    }
  }

  /** A typed 0: take the commit back, copies included, and leave the sources
   *  as they were. The window stays open on them, holding no history step,
   *  so a following value lays the commit again. */
  private _takeBack(spec: RetypeSpec, typedText: string): void {
    const outcome = this.retype.retract()
    if (outcome === 'stale') {
      this._noteEnded()
      this._carryIntoEnded(typedText)
    }
    if (outcome !== 'ok') return
    const copyState = this.tapped ?? spec.copyState
    const linked = copyState === spec.copyState ? spec.linked : linkedFor(copyState, getCopiesLinked())
    this.arrayHot = null
    this.arrayTyped = ''
    this.arrayLast = null
    this.tapped = null
    if (spec.guide !== null) {
      this.guides.landed(spec.guide)
    } else {
      this.selection = spec.nodes
      this.carriedGuides = spec.guides
      // A full refresh: the copies' meshes have to go.
      this.onArrayCommit(spec.nodes, spec.guides)
      this._landedOnAcquired()
    }
    this._noteLanded()
    this.retype.armHeld({ ...spec, copyState, linked, zeroed: true })
  }

  /** The window just ended: a hot array becomes the array window's ended
   *  state, which shows the array sentence (D35, D41). */
  private _noteEnded(): void {
    if (this.arrayHot !== null) {
      this.arrayHot = null
      this.endedArray.arm()
      this.endedArray.end()
      this.endedAsArray = true
    } else {
      this.endedAsArray = false
    }
  }

  /** Drop the ended state and its box (a press, a cancel, a tool switch). */
  private _closeEnded(): void {
    this.endedArray.reset()
    this.endedAsArray = false
    if (this._endedText !== '') {
      this._endedText = ''
      this.onMeasurementCb('')
    }
  }

  private _endedCaptures(key: string): boolean {
    return this.endedAsArray ? this.endedArray.endedCaptures(key) : this.retype.endedCaptures(key)
  }

  private _endedKey(key: string): string | null {
    return this.endedAsArray ? this.endedArray.endedKey(key) : this.retype.endedKey(key)
  }

  private _carryIntoEnded(typed: string): void {
    let shown: string | null = null
    for (const ch of typed) shown = this._endedKey(ch)
    this._showEnded(shown)
  }

  /** Show the ended buffer in the error color; null hides the box. */
  private _showEnded(text: string | null): void {
    this._endedText = text ?? ''
    if (text === null) {
      this.onMeasurementCb('')
      return
    }
    const blocked: BlockedEntry = this.endedAsArray
      ? { code: 'RetypeEnded', reason: t`The copies are already placed. Click to start again.` }
      : { code: 'RetypeEnded', reason: t`Rotate already finished. Click to start again.` }
    this.onMeasurementCb(this.endedAsArray ? shownList(text.replace(/[xX*]/g, '×')) : angleReadout(text), { blocked })
  }

  /** The host opened or replaced the document: every handle the tool holds
   *  belongs to the old one. */
  onDocumentReset(): void {
    this.nodesAcquired = false
    this._resetToIdle()
  }

  /** Undo or redo ends a live gesture: what it was measured on may have
   *  moved or gone. */
  onHistoryChanged(): void {
    if (this.stage.kind !== 'idle') this.cancel()
  }

  /** Whether what the live gesture works on has changed since it began. */
  private _targetsMoved: () => boolean = () => false

  /** End a gesture whose targets have gone, or moved under it. */
  private _dropGestureWithoutTargets(): void {
    if (this.stage.kind === 'idle') return
    const { nodes, guide, guides } = this.stage
    const held = guide === null ? guides : [...guides, guide]
    if (gestureTargetsGone(this.wasmScene, nodes, held, this._activeInstance) || this._targetsMoved()) this.cancel()
  }

  /** The document changed: a window another write made stale ends now, with
   *  no key needed, and its measurement clears (D37 b). */
  onDocumentChanged(): void {
    this._dropGestureWithoutTargets()
    if (this.stage.kind !== 'idle' || !this.retype.check()) return
    this._noteEnded()
    this.typed = ''
    this.arrayTyped = ''
    this._endedText = ''
    this.onMeasurementCb('')
  }

  /** The host disarms (Undo, Redo, delete): the window ends, and typed keys
   *  after it show blocked (D38). */
  endRetype(): void {
    if (this.stage.kind !== 'idle' || !this.retype.isOpen) return
    this.retype.end()
    this._noteEnded()
    this.typed = ''
    this.arrayTyped = ''
    this._endedText = ''
    this.onMeasurementCb('')
  }

  /** Key-time staleness (D37 a): a value half typed in the open window moves
   *  into the ended buffer, so the keys already typed are not lost. */
  private _checkRetype(): void {
    if (this.stage.kind !== 'idle') return
    if (!this.retype.check()) {
      if (!this.retype.isOpen || !this._selectionMoved()) return
      this.retype.end()
    }
    const carried = this.typed
    this.typed = ''
    this.arrayTyped = ''
    this._noteEnded()
    this._carryIntoEnded(carried)
  }

  /** After a refused retype whose window survived (the document was put
   *  back as it was), re-stamp the array window's history identity: the
   *  attempt's undo/redo moved the generation, and the next ×N would be
   *  rejected as 'model changed'. */
  private _restampArrayWindow(): void {
    if (this.arrayHot === null || !this.retype.isOpen) return
    this.arrayHot = { ...this.arrayHot, historyGen: this.wasmScene.history_generation().toString() }
  }

  /**
   * Re-space the array the window last resolved so its single-copy angle is
   * `theta` (SketchUp: after `3x`, typing a new angle re-fans all three
   * copies), keeping the resolved count and multiply/divide mode. The array
   * window is re-stamped on the new angle so a further `Nx` continues from it.
   */
  private _relayArray(hot: RetypeSpec, theta: number): boolean {
    const spec = this.arrayLast
    const arr = this.arrayHot
    if (spec === null || arr === null) return this._commitHot(hot, theta)
    const per = spec.mode === 'divide' ? theta / spec.count : theta
    try {
      const affines: Float64Array[] = []
      for (let k = 1; k <= spec.count; k += 1) {
        affines.push(affineToFloat64(rotateAboutPivotAxis(
          hot.pivot[0], hot.pivot[1], hot.pivot[2], hot.axis[0], hot.axis[1], hot.axis[2], per * k,
        )))
      }
      const genBefore = this.wasmScene.history_generation()
      const laid = { ...arr, linked: hot.linked, copyState: hot.copyState }
      const created = this._layArray(laid, affines, spec.count)
      this.arrayHot = {
        ...laid,
        recorded: this.wasmScene.history_generation() !== genBefore,
        theta,
        historyGen: this.wasmScene.history_generation().toString(),
      }
      this._landArray(created)
      return true
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      return false
    }
  }

  /** Lay the hot rotation down at `theta`, under the copy toggle it was committed with. */
  private _commitHot(hot: RetypeSpec, theta: number): boolean {
    const prev = this.copyState
    this.copyState = hot.copyState
    this.retypeLinked = hot.linked
    try {
      return this._commit(hot.nodes, hot.guide, hot.guides, hot.pivot, hot.axis, theta)
    } finally {
      this.copyState = prev
      this.retypeLinked = null
    }
  }

  /** One `duplicate_selection_array` call over `nodes`, mapped to NodeRefs —
   * MoveTool's identical helper. A linked copy goes through the call that
   * reports its wraps; the returned nodes are then placements. Carried
   * `guides` take the mixed call, which copies them in the same step and
   * reports the wraps either way. */
  private _duplicateArray(
    nodes: readonly NodeRef[],
    guides: readonly bigint[],
    affineF64: Float64Array,
    count: number,
    linked: boolean,
  ): CopyResult {
    this.linkedWraps = []
    const kinds = new Uint8Array(nodes.map((n) => nodeKindToNumber(n.kind)))
    const ids = new BigUint64Array(nodes.map((n) => n.id))
    if (guides.length > 0 || linked) {
      const result = parseLinkedResult(
        guides.length > 0
          ? this.wasmScene.duplicate_mixed_selection_array(kinds, ids, new BigUint64Array(guides), affineF64, count, linked)
          : this.wasmScene.duplicate_selection_array_linked(kinds, ids, affineF64, count),
      )
      this.linkedWraps = result.linked
      return { nodes: result.nodes, guides: result.guides }
    }
    const copies = this.wasmScene
      .duplicate_selection_array(kinds, ids, affineF64, count, false)
      .map(nodeRefFromJs)
    return { nodes: copies, guides: [] }
  }

  /** The array buffer as a readout, with the display glyph for `x`. */
  private _arrayReadout(): string {
    return shownList(this.arrayTyped.replace('x', '×'))
  }

  /** Lay `count` copies: the drawn half through cumulative affines, the
   *  object half through one `duplicate_selection_array` call (its mixed
   *  twin when guides are carried) — one undo step, atomic. A hot guide's
   *  copies go through one `duplicate_guide_array` call on the step
   *  (`affines[0]`). */
  private _layArray(
    arr: { sketchSources: NodeRef[]; copySources: NodeRef[]; guide: bigint | null; guides: bigint[]; linked: boolean },
    affines: readonly Float64Array[],
    count: number,
  ): ArrayLanding {
    if (arr.guide !== null) {
      const copies = this.wasmScene.duplicate_guide_array(arr.guide, affines[0], count)
      return { guide: copies[copies.length - 1] }
    }
    let guides: bigint[] = []
    const nodes = copyOwnersAndDrawing(
      this.wasmScene,
      arr.copySources,
      arr.sketchSources,
      affines,
      () => {
        const copies = this._duplicateArray(arr.copySources, arr.guides, affines[0], count, arr.linked)
        guides = copies.guides
        return copies.nodes
      },
      arr.guides.length > 0,
    )
    return { nodes, guides }
  }

  /**
   * A refused resolve. The previous commit's one entry was already
   * retracted and the refused attempt aborted its own history bracket, which
   * restores the document, redo stack included, exactly: one redo brings the
   * previous array (or the single copy) back.
   */
  private _restoreAfterRefusedArray(hot: NonNullable<RotateTool['arrayHot']>, genBefore: bigint): void {
    try {
      if (this.wasmScene.history_generation() !== genBefore) throw new Error('history moved during a refused array')
      if (hot.recorded) this.wasmScene.scene_redo().free()
      this.arrayHot = { ...hot, historyGen: this.wasmScene.history_generation().toString() }
      // The undo + redo moved the generation: re-arm the retype window on
      // the restored entry, or an angle typed next reports 'stale'.
      this._armRetype({ nodes: [...hot.copySources, ...hot.sketchSources], guide: hot.guide, guides: hot.guides, pivot: hot.pivot, axis: hot.axis, theta: hot.theta, copyState: hot.copyState, linked: hot.linked }, hot.recorded)
    } catch {
      this.arrayHot = null
    }
  }

  /**
   * Resolve the typed ×N / /N array against the hot copy commit — MoveTool's
   * `_resolveArray` idiom, adapted to a rotation AND to sketch sources (see
   * the class doc comment): retract the previous array's one step
   * (guarded by the HISTORY GENERATION), then reissue at the new count —
   * the object half through ONE `duplicate_selection_array` call (the
   * kernel composes the per-step rotation affine CUMULATIVELY, so N copies
   * land at θ, 2θ, …, Nθ about the same pivot/axis), the sketch half by
   * building those same N cumulative affines here and handing them to
   * `duplicateSketchSelectionByAffineArray`. `/N` divides the swept angle
   * instead of repeating it — dividing recomputes every affine from the
   * (unchanged) originally-committed `hot.theta`, so re-typing `/N` after an
   * earlier `×M` always divides the ORIGINAL sweep, never the last resolve's.
   */
  private _resolveArray(): void {
    // The resolve refreshes the document: that is not another write (D36).
    this.retype.ownWrite(() => this._resolveArrayOwn())
  }

  private _resolveArrayOwn(): void {
    const current = this.arrayHot
    // A copy kind tapped since the copy applies to its array too.
    const kind = this.tapped
    const hot = current === null || kind === null || kind === 'off'
      ? current
      : { ...current, copyState: kind, linked: linkedFor(kind, getCopiesLinked()) }
    const typedText = this.arrayTyped
    const spec = parseArraySpec(this.arrayTyped)
    this.arrayTyped = ''
    this.onMeasurementCb('')
    if (hot === null || spec === null) return

    const cap = this.wasmScene.max_array_count()
    if (spec.count > cap) {
      const limit = formatNumber(cap, { grouping: false })
      this.onToast(
        plural(cap, { one: `Array copy is limited to ${limit} copy`, other: `Array copy is limited to ${limit} copies` }),
      )
      return
    }

    if (this.wasmScene.history_generation().toString() !== hot.historyGen) {
      // Found too late: the window is over and the text goes back (D41).
      this.retype.end()
      this._noteEnded()
      this._carryIntoEnded(typedText)
      return
    }

    const theta = spec.mode === 'divide' ? hot.theta / spec.count : hot.theta

    // Retract the previous commit/resolve: one entry, or none when it
    // recorded nothing.
    if (hot.recorded) this.wasmScene.scene_undo().free()

    const genBefore = this.wasmScene.history_generation()
    let created: ArrayLanding
    try {
      // One cumulative affine per copy: θ, 2θ, …, Nθ about the same
      // pivot/axis. The object half only needs the STEP affine (the kernel
      // call composes it); the sketch half has no such primitive, so it
      // gets every cumulative affine up front.
      const affines: Float64Array[] = []
      for (let k = 1; k <= spec.count; k += 1) {
        affines.push(
          affineToFloat64(
            rotateAboutPivotAxis(
              hot.pivot[0], hot.pivot[1], hot.pivot[2],
              hot.axis[0], hot.axis[1], hot.axis[2],
              theta * k,
            ),
          ),
        )
      }
      created = this._layArray(hot, affines, spec.count)
    } catch (err) {
      this._restoreAfterRefusedArray(current ?? hot, genBefore)
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
      return
    }

    const recorded = this.wasmScene.history_generation() !== genBefore
    this.arrayHot = {
      ...hot,
      recorded,
      historyGen: this.wasmScene.history_generation().toString(),
    }
    this.arrayLast = spec
    // An angle typed now re-spaces THIS array (see `_relayArray`).
    this._armRetype({ nodes: [...hot.copySources, ...hot.sketchSources], guide: hot.guide, guides: hot.guides, pivot: hot.pivot, axis: hot.axis, theta: hot.theta, copyState: hot.copyState, linked: hot.linked }, recorded)
    this._landArray(created)
  }

  private _resetToIdle(): void {
    this.heldAngle = null
    this.shiftDown = false
    this.retype.close()
    this.endedArray.reset()
    this.endedAsArray = false
    this._endedText = ''
    this.stage = { kind: 'idle' }
    this.lockedNormal = null
    this.candidateNormal = null
    this.lastSnapPoint = null
    this.typed = ''
    this.arrayHot = null
    this.arrayTyped = ''
    this._clearDisk()
    clearPreview(this.preview)
    this.stretch = null // clearPreview disposed it
    this.refLink = null // disposed with the preview
    this.onMeasurementCb('')
  }

  /**
   * Update the ghost mesh by applying the rotation delta to its THREE.js matrix.
   * We reset and recompute rather than incrementally rotating so the preview
   * stays accurate on every pointer move.
   */
  private _applyPreviewRotation(mesh: THREE.Object3D, pivot: Vec3, axis: Vec3, theta: number): void {
    mesh.position.set(0, 0, 0)
    mesh.rotation.set(0, 0, 0)
    mesh.updateMatrix()

    const affine = rotateAboutPivotAxis(pivot[0], pivot[1], pivot[2], axis[0], axis[1], axis[2], theta)
    const m4 = new THREE.Matrix4()
    m4.set(
      affine[0], affine[1], affine[2], affine[3],
      affine[4], affine[5], affine[6], affine[7],
      affine[8], affine[9], affine[10], affine[11],
      0, 0, 0, 1,
    )
    mesh.applyMatrix4(m4)
    this.stretch?.update(affineToFloat64(affine))
  }

  /**
   * Rebuild the protractor: a ring (LineLoop) centered at `center`, lying in the
   * plane ⊥ `normal`, colored `color`. When `locked`, render at full opacity
   * with a short normal-axis tick so the lock is obvious; otherwise render
   * lighter. `spokes` are in-plane unit directions drawn as radial arms (the
   * baseline and swept-angle arms during a sweep).
   */
  private _updatePreviewDisk(center: Vec3, normal: Vec3, color: number, locked: boolean, spokes: Spoke[]): void {
    this._clearDisk()

    const unitNormal = normalize3(normal) ?? WORLD_UP
    const { u, v } = planeBasis(unitNormal)

    const ringPts = new Float32Array(DISK_SEGMENTS * 3)
    for (let i = 0; i < DISK_SEGMENTS; i++) {
      const theta = (i / DISK_SEGMENTS) * Math.PI * 2
      const c = Math.cos(theta), s = Math.sin(theta)
      ringPts[i * 3 + 0] = DISK_UNIT_RADIUS * (c * u[0] + s * v[0])
      ringPts[i * 3 + 1] = DISK_UNIT_RADIUS * (c * u[1] + s * v[1])
      ringPts[i * 3 + 2] = DISK_UNIT_RADIUS * (c * u[2] + s * v[2])
    }
    const ringGeo = new THREE.BufferGeometry()
    ringGeo.setAttribute('position', new THREE.BufferAttribute(ringPts, 3))
    const ringMat = new THREE.LineBasicMaterial({
      color,
      depthTest: false,
      transparent: !locked,
      opacity: locked ? 1 : 0.5,
    })
    const ring = new THREE.LineLoop(ringGeo, ringMat)

    const group = new THREE.Group()
    group.position.set(center[0], center[1], center[2])
    // Placeholder scale — updateDiskScale() corrects it next render frame
    // (avoids a one-frame flash at the unit radius before the screen-constant
    // size is applied). ~4 m fallback distance, at the reference fov/viewport.
    group.scale.setScalar(
      screenConstantWorldHalf(DISK_SCREEN_PX, 4, tanHalfFovRad(LEGACY_REFERENCE_FOV_DEG), LEGACY_REFERENCE_VIEWPORT_HEIGHT_PX),
    )
    group.add(ring)

    if (locked) {
      const tickPts = new Float32Array([
        0, 0, 0,
        unitNormal[0] * DISK_TICK_LENGTH,
        unitNormal[1] * DISK_TICK_LENGTH,
        unitNormal[2] * DISK_TICK_LENGTH,
      ])
      const tickGeo = new THREE.BufferGeometry()
      tickGeo.setAttribute('position', new THREE.BufferAttribute(tickPts, 3))
      const tickMat = new THREE.LineBasicMaterial({ color, depthTest: false })
      group.add(new THREE.LineSegments(tickGeo, tickMat))
    }

    for (const spoke of spokes) {
      const armPts = new Float32Array([
        0, 0, 0,
        spoke.dir[0] * DISK_UNIT_RADIUS,
        spoke.dir[1] * DISK_UNIT_RADIUS,
        spoke.dir[2] * DISK_UNIT_RADIUS,
      ])
      const armGeo = new THREE.BufferGeometry()
      armGeo.setAttribute('position', new THREE.BufferAttribute(armPts, 3))
      const armMat = new THREE.LineBasicMaterial({ color: spoke.color, depthTest: false })
      group.add(new THREE.LineSegments(armGeo, armMat))
    }

    this.preview.add(group)
    this.previewDisk = group
  }

  private _clearDisk(): void {
    if (this.previewDisk === null) return
    for (const child of this.previewDisk.children) {
      if (child instanceof THREE.LineLoop || child instanceof THREE.LineSegments) {
        child.geometry.dispose()
        if (child.material instanceof THREE.Material) {
          child.material.dispose()
        }
      }
    }
    this.preview.remove(this.previewDisk)
    this.previewDisk = null
  }
}
