/**
 * PushPullTool — hover-highlight + drag to extrude/push-pull.
 *
 * Gesture (two-click mode):
 *   1. Hover: snap() → highlight face when on-face snap with element
 *   2. First click: enter drag mode, record anchor point + normal axis
 *   3. Move: project ray onto normal axis from anchor → ghost preview height
 *   4. Second click: commit extrude_region or push_pull
 *   5. Esc: cancel
 *
 * Calls onCommit after each successful commit.
 * Throws kernel "CODE: message" errors as toasts via onToast.
 */

import { t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { Tool, Snap, EditContext, SnapConstraint, HoverFace, OnMeasurement, BlockedEntry } from './types'
import { editContextEq } from './types'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import { DETACH_MODIFIER_LABEL } from '../platform'
import { projectRayOntoAxis, applyAffine3x4, transformNormalThroughPose } from '../viewport/geoHelpers'
import { parseKernelErrorCode, kernelErrorMessage } from '../kernelErrors'
import { pushPullBlendMessage } from './pushPullBlendErrors'
import { effectsOf, effectsNoticeText, effectsPreviewText, type BlendEffects } from './fillet/effectsText'
import { editLengthBuffer, isLengthInputKey } from './moveInput'
import { extendsEntry, isEntryKey, refusalFor, typeInto, unreadableEntry, noteTypedAttempt } from './typedEntry'
import { RetypeWindow, idleRetypeCapturesKey } from './retypeWindow'
import { displayedLength } from './displayedValue'
import { readHealthReport } from '../health/healthReport'
import { formatLength, parseLengthToMeters, getLengthUnit, typedLengthReadout } from '../settings/units'
import { buildSweptPrismPreview, clearPreview } from './transformPreview'
import { cueColors } from './FollowMeTool'
import {
  readPreviewTint,
  PREVIEW_EXTRUDE_NEW_FALLBACK,
  PREVIEW_EXTRUDE_NEW_TOKEN,
  PREVIEW_PUSHPULL_FALLBACK,
  PREVIEW_PUSHPULL_TOKEN,
} from './previewTint'
import { lockHintForPick } from '../lock/lockModel'
import { defaultFaceEligible, ineligibleFaceHint, sessionIsOpen, worldFaceNormal, EDIT_CONTEXT_HINT_CODE, FacePickCache, type FaceEligible, type RawFacePick } from './faceDraw'
import { ctxOfFace, type PlaneUnitsScene } from './planeUnits'
import { pickPolicyGeneration } from './pickPolicy'
import { regionUnderRay } from './regionPick'
import { drawnRegionInScope, pickDrawnRegion, type RegionPick } from './drawnRegionPick'
import { pickRegionAt, rayOntoPlaneAt } from './profilePick'
import { sameOutline, stillUnderAnchor } from './heldOutline'

/** Snap kinds whose point is a deliberate depth reference for push/pull — the
 * cursor was parked on a real feature. `on-face` is excluded on purpose: it
 * fires continuously during a drag and would hijack the free-drag depth.
 * `on-axis` is excluded too: the drag carries no anchor, so the only axis
 * candidates are the drawing axes through the origin, and the point on one
 * of those nearest the cursor ray is a fact about where the eye happens to
 * sit, not a depth the user chose — pulling a ground rectangle up past the
 * blue axis flipped the preview BELOW the ground the instant the cursor
 * crossed the axis line, and crossing the red or green axis dropped it to
 * zero. A guide line stays: the user placed it on purpose. */
const HARD_SNAP_KINDS = new Set([
  'endpoint',
  'center',
  'quadrant',
  'tangent',
  'midpoint',
  'intersection',
  'on-edge',
  'on-intersection-line',
  'on-guide',
])

/** Metres of perpendicular depth below which a hard snap counts as lying ON
 *  the plane of the face being pushed — the face's own boundary edges, the
 *  midpoints of those edges, a neighbouring coplanar face's corner. Such a
 *  point names the plane the face is already in, so "pull to it" means a
 *  zero-length push/pull: never what a drag past it intends, and exactly
 *  what made a steady pull up from a ground rectangle drop to 0 m every time
 *  the cursor crossed one of the rectangle's own edges. The kernel's plane
 *  tolerance scale (`GROUND_PLANE_EPS`), well below any drawn feature. */
const COPLANAR_SNAP_EPS_M = 1e-9

/** Ray depth (metres) a drawn sketch region must be NEARER than the object
 *  face on the same ray to take the pick over it — a real "in front of" by
 *  more than rounding, so a region drawn ON a face (coplanar with it) still
 *  yields to the face it lies on. */
const REGION_IN_FRONT_EPS_M = 1e-9

/**
 * Minimum inward (negative) live-drag distance, in meters, that counts as a
 * deliberate "push inward" when committing a typed push/pull. A real inward
 * drag moves the cursor by many pixels — millimeters or more of world
 * distance — so this sits far below any intentional pull yet far above the
 * ~1e-15 m floating-point wobble a still cursor picks up from the camera
 * projection. Its sole job is to stop that wobble from flipping the extrude
 * direction when the user typed a distance without dragging (see
 * `_commitFromTyped`).
 */
const MIN_INWARD_DRAG_M = 1e-9

/**
 * Whether a picked sketch region sits IN FRONT of the object face picked on
 * the same ray — nearer by more than `REGION_IN_FRONT_EPS_M`. A drawn region
 * is opaque to the pick exactly as it is to snapping (the inference crate's
 * occlusion cull already counts sketch faces): a vertical rectangle standing
 * on a cube's top edge, seen with the cube's top face visible THROUGH it,
 * must push/pull as the rectangle everywhere on its fill, not as the cube
 * wherever the cube happens to lie behind (GitHub issue 13 — "On Face" on
 * the part of the rectangle with nothing behind it, "On Plane" and the CUBE
 * extruding on the rest). No face on the ray at all also counts as "in
 * front"; no region never does.
 */
export function regionInFrontOfFace(
  region: RegionPick | null,
  face: RawFacePick | null,
  faceEligible = true,
  regionInScope: boolean | null = null,
  faceLocked = false,
): boolean {
  if (region === null) return false
  if (face === null) return true
  // A locked face that the tool could otherwise act on: a drawn region wins
  // only when it lies ON the face (or nearer than it), in an editing scope or
  // not. A region behind it is not what the cursor is on, whoever is "in
  // scope": the locked face takes the click and says Locked.
  if (faceLocked) return region.depth <= face.depth + REGION_COPLANAR_EPS_M
  // Shaded or X-ray with an editing scope: the kernel's picks landed on the nearest
  // thing INSIDE the scope, falling back to the nearest of any owner when
  // nothing in scope lay under the ray. When exactly one of the two is the
  // in-scope one it wins, whatever the depth — depth only orders two
  // candidates of the same standing.
  if (regionInScope !== null) {
    if (faceEligible && !regionInScope) return false
    if (!faceEligible && regionInScope) return true
  }
  // A detached shape lying on a face is what the cursor is on: it was drawn
  // to stay apart from the face, so a tie goes to it (D8). So does free
  // drawing lying ON a face that cannot be pushed from here (a group's or
  // component's face, drawn on from outside). Either pulls into a new object
  // of its own.
  if (region.detached || !faceEligible) return region.depth <= face.depth + REGION_COPLANAR_EPS_M
  return region.depth < face.depth - REGION_IN_FRONT_EPS_M
}

/** How far behind a non-pushable face a region may lie and still count as
 *  lying on it (metres along the ray): the two are the same plane, picked
 *  through two code paths. */
const REGION_COPLANAR_EPS_M = 1e-7

export type PushPullTarget =
  | {
      kind: 'region'
      sketchHandle: bigint
      regionHandle: bigint
      normal: [number, number, number]
      /** The instance to extrude THROUGH (component-edit-parity.md phase
       *  A2) — set when the region's sketch is a member of the entered
       *  instance's definition, else null (a world sketch, extruded via the
       *  plain `extrude_region`). Doubles as the ghost preview's pose source
       *  (`_drawGhostPreview`): `region_boundary` answers in DEFINITION-local
       *  coordinates for a def-owned sketch, so the swept-prism ghost maps
       *  it through this instance's pose before drawing. */
      instance: bigint | null
    }
  | {
      kind: 'face'
      objectHandle: bigint
      faceHandle: bigint
      normal: [number, number, number]
      /** The instance the face was picked THROUGH (component-edit-parity.md
       *  phase A2) — null for a plain world object. `face_boundary` answers
       *  in the object's own LOCAL (definition) frame for a component
       *  member, exactly like `region_boundary` above, so the ghost preview
       *  maps it through this same pose. */
      instance: bigint | null
      /** The face is locked, so the pull started as a new object (nothing
       *  else is allowed there) and stays one until the gesture ends,
       *  whatever Ctrl/Cmd does meanwhile. */
      newObjectOnly?: boolean
    }

/**
 * What a click at the idle cursor would do — the one answer `snapConstraint`
 * (the hover plane), `_updateHoverRefusal` (the cursor hint), `hoverFace`
 * (the face cue) and `onPointerDown` (the commit) all read, so the cue can
 * never light one thing while the click takes another.
 */
type IdleTarget =
  | {
      kind: 'face'
      object: bigint
      /** The face that would move, after routing through the plane's listing
       *  (a rectangle drawn on a face is its own sub-face). */
      face: bigint
      instance: bigint | null
      /** World-space unit normal of `face`. */
      normal: [number, number, number]
      /** The face is locked: only a new object may be pulled from it. */
      locked: boolean
    }
  | {
      kind: 'region'
      sketch: bigint
      region: bigint
      instance: bigint | null
      detached: boolean
      /** The region's sketch plane exactly as `sketch_plane` answered it
       *  (definition-local for a def-owned sketch). */
      plane: ArrayLike<number>
      /** The drag axis: the plane normal, pose-mapped for an instance. */
      normal: [number, number, number]
    }
  | { kind: 'refused'; hint: string; code: string }

export type OnPushPullCommit = (objectId: bigint) => void
export type OnToast = (message: string, code?: string) => void
export type { OnMeasurement }
export type OnExtrudeAsNewModeChange = (on: boolean) => void

type Stage =
  | { kind: 'idle' }
  | {
      kind: 'dragging'
      target: PushPullTarget
      anchor: [number, number, number]
      /** Last computed signed distance */
      distance: number
    }

/** `|M^-T n|` for the linear part `M` of a row-major 3×4 `pose` and a unit
 *  normal `n`: the length in the posed geometry's own frame of a unit world
 *  push along the face's world normal. Null for a flat (singular) pose. */
function localPerWorld(pose: ArrayLike<number>, n: ArrayLike<number>): number | null {
  const x = [pose[0], pose[1], pose[2]]
  const y = [pose[4], pose[5], pose[6]]
  const z = [pose[8], pose[9], pose[10]]
  const cross = (a: number[], b: number[]) =>
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
  const rows = [cross(y, z), cross(z, x), cross(x, y)]
  const det = Math.abs(x[0] * rows[0][0] + x[1] * rows[0][1] + x[2] * rows[0][2])
  if (!(det > 1e-12)) return null
  return Math.hypot(...rows.map((r) => r[0] * n[0] + r[1] * n[1] + r[2] * n[2])) / det
}

/**
 * The push/pull just committed, kept in a `RetypeWindow` (retypeWindow.ts)
 * so a distance typed AFTER the commit click redoes it at that distance —
 * SketchUp's "pull roughly, then type the exact depth". A positive value
 * keeps the committed direction, a negative one flips it. `extrudeAsNew`
 * says whether the commit made a new object (the Ctrl mode, which a
 * component edit overrides with an ordinary push), re-applied for the redo. A
 * REGION target's handle does not survive the redo's undo — extruding a
 * region consumes it, and the kernel's undo re-mints the sketch's edges
 * with fresh handles (`restore_edges`: "callers re-query") — so the region
 * is re-picked at the remembered click point before every re-commit.
 */
type RetypeSpec = {
  target: PushPullTarget
  distance: number
  extrudeAsNew: boolean
  /** The first click's point on the face/region — where a REGION target is
   *  re-picked after the retype's undo (see `_commitHot`). */
  anchor: [number, number, number]
  /** The kernel's blocked verdict on pushing the face all the way through,
   *  asked just before the first commit, or null when that push is not
   *  blocked or was not asked about. Every retype undoes back to that same
   *  pre-commit object, so the answer holds for the life of the window: a
   *  typed size at or past `from` (object units, direction `sign`) is
   *  blocked for `reason`. After a through cut the committed document has
   *  no face left to ask about; this is what still sees it. */
  through: RetypeThrough | null
}

type RetypeThrough = { sign: number; from: number; reason: string }

export class PushPullTool implements Tool {
  readonly name = 'Push/Pull'
  /** Click-drag-release works as well as click-click (Tool.dragCommits). */
  readonly dragCommits = true

  /** Live status-bar guidance for the current stage (see Tool.statusHint). */
  statusHint(): string {
    // The tap takes Ctrl or ⌘; the hint names the platform's own.
    const key = DETACH_MODIFIER_LABEL
    if (this.stage.kind === 'idle') {
      // A face the tool cannot push explains itself while hovered — the
      // same line the refused click toasts, shown BEFORE the click, in the
      // status bar and (`hoverHint`) beside the cursor.
      // A blocked retype outranks it: the entry holds a number Enter will
      // not build, and this is the only place that says why.
      const retypeBlocked = this._liveRetypeBlock()
      if (retypeBlocked !== null) return retypeBlocked
      if (this._hoverRefusal !== null) return this._hoverRefusal
      if (this.retype.isOpen) {
        return t`Type an exact distance to redo the push/pull you just made — or click another face; double-click repeats the last distance.`
      }
      // Not inside a component, where Ctrl/Cmd still pushes the face.
      return this._makesNewObject()
        ? t`Click a face to push or pull it — double-click repeats the last distance. ${key} is on — extrudes a new object.`
        : t`Click a face to push or pull it — double-click repeats the last distance.`
    }
    // A depth the kernel says cannot be built says why, in words as well as
    // in the ghost's blocked color.
    if (this._blockedReason !== null) return this._blockedReason
    if (this._latchedNewObject()) {
      return t`This face is locked, so this makes a NEW object. Move to extrude, click to commit — or type an exact distance.`
    }
    // A face of a component is pushed whichever way Ctrl/Cmd stands, so
    // neither line below may offer a new object there.
    if (this._activeComponent !== null && this.stage.target.kind === 'face') {
      return t`Drag inward or outward, click to commit — or type an exact distance.`
    }
    return this.extrudeAsNewMode
      ? t`Move to extrude a NEW object, click to commit — or type an exact distance. Tap ${key} to push/pull instead.`
      : t`Move to extrude, click to commit — or type an exact distance. Tap ${key} to extrude a new object instead.`
  }

  private stage: Stage = { kind: 'idle' }

  /** Why the push at the depth now dragged (or typed) cannot be built, from
   *  the kernel's dry run (`push_pull_verdict`), or null. While set, the
   *  ghost is drawn in the blocked color and a click or Enter commits
   *  nothing; the drag stays open so the person can back off. */
  private _blockedReason: string | null = null

  /** The verdict this drag already has for every depth past the point where
   *  the sweep leaves nothing of the object beyond it (`same_from`): such a
   *  push has one outcome however much farther it goes, so the through
   *  boolean runs once per drag there, not on every pointer move. Distances
   *  in the object's own units; `sign` is the push's direction. */
  private _throughMemo: { sign: number; from: number; reason: string | null } | null = null

  /** Why the number typed in the retype window cannot be built, or null
   *  (see `_retypeVerdict`). Shown in place of the retype prompt; Enter then
   *  changes nothing. */
  private _retypeBlocked: string | null = null

  /** The reach (`same_from`) the kernel last gave this drag, by direction:
   *  where the push leaves nothing of the object beyond, so the depth to
   *  ask about for the window's through verdict (`RetypeSpec.through`). */
  private _reach: { sign: number; from: number } | null = null

  /** `_retypeBlocked` while it still describes the document: the window is
   *  open and nothing was recorded since its commit (a console, plugin or
   *  history-panel edit makes the window stale, and Enter then says so). */
  private _liveRetypeBlock(): string | null {
    return this._retypeBlocked !== null && this.retype.isCurrent ? this._retypeBlocked : null
  }

  /** What the push now previewed removes or leaves plain among the
   *  fillets on its object (shown beside the cursor), or null. */
  private _effects: BlendEffects | null = null
  private preview: THREE.Group
  private wasmScene: WasmScene
  private onCommit: OnPushPullCommit
  private onToast: OnToast
  private onMeasurementCb: OnMeasurement

  /** VCB buffer — raw string being typed by the user. While IDLE with the
   *  retype window open it is the post-commit distance being typed. */
  private typed: string = ''

  /** The text of the ended window's buffer, as last shown (the buffer itself
   *  lives in `retype`). Non-empty only in the `ended` state (D39). */
  private _endedText: string = ''
  /** True while the typed buffer shows red as a zero distance (D43). */
  private _zeroBlocked = false
  /** True while the typed buffer shows red as unreadable. */
  private _unreadableBlocked = false
  private _zeroTimer: ReturnType<typeof setTimeout> | null = null

  /** The push/pull just committed, redoable at a typed distance until the
   *  next pointer action, Escape, tool switch, or other document mutation
   *  (see `RetypeSpec` and retypeWindow.ts). */
  private readonly retype: RetypeWindow<RetypeSpec>

  /** The snap last seen on hover (for highlight logic) */
  lastSnap: Snap | null = null

  /** Per-pointer-event `pick_face` memo for `snapConstraint`'s idle hover —
   *  see `FacePickCache` in faceDraw.ts (same pattern as the draw tools). */
  private readonly _pickCache = new FacePickCache()

  /**
   * Last successfully committed signed distance (meters, along the face
   * normal — negative recesses), session-lived on this tool instance:
   * double-click repeats it on whatever face/region is clicked next. `null`
   * until the first commit this activation; a fresh `PushPullTool` (every
   * tool switch mints one — see Viewport's `makePushPullTool`) starts with
   * no repeat armed, matching SketchUp's per-activation memory.
   */
  private lastCommittedDistance: number | null = null

  /**
   * Durable per-gesture toggle (tap Ctrl/Cmd to flip — the Move-copy idiom:
   * `MoveTool.ts` reads Alt the same way in `onKey`, not a live per-click
   * modifier read like Paint's whole-object fill in `Viewport.tsx`). A live
   * read doesn't fit here: Push/Pull is a click-drag-click gesture, and the
   * modifier must survive released keys through the whole drag exactly like
   * Move's copy toggle, not just whatever was held at one instant. While
   * on, a solid-face commit routes through `extrude_face_as_new_object`
   * (a NEW coincident object, source untouched) instead of `push_pull`.
   */
  private extrudeAsNewMode: boolean = false
  private onExtrudeAsNewModeChange: OnExtrudeAsNewModeChange

  private onSharedShapeEdit: (instance: bigint) => void = () => {}

  /** Hear of a commit through a placement (`push_pull_in_component` and
   *  `thicken_sheet_in_instance`), before `onCommit` refreshes. */
  setOnSharedShapeEdit(cb: (instance: bigint) => void): void {
    this.onSharedShapeEdit = cb
  }

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    onCommit: OnPushPullCommit,
    onToast: OnToast,
    onMeasurement: OnMeasurement = () => { /* no-op */ },
    onExtrudeAsNewModeChange: OnExtrudeAsNewModeChange = () => { /* no-op */ },
  ) {
    this.wasmScene = wasmScene
    this.preview = previewGroup
    this.onCommit = onCommit
    this.onToast = onToast
    this.onMeasurementCb = onMeasurement
    this.retype = new RetypeWindow(wasmScene, { buffer: isLengthInputKey })
    this.onExtrudeAsNewModeChange = onExtrudeAsNewModeChange
  }

  // ── Optional Tool interface extensions ─────────────────────────────────────

  capturingInput(): boolean {
    return this.stage.kind === 'dragging'
  }

  /** Armed for Escape's purposes while dragging or while a post-commit
   *  distance is being typed (see `toolHasArmedGesture` in tools/types.ts). */
  hasArmedGesture(): boolean {
    return this.capturingInput() || this.typed !== '' || this._endedText !== ''
  }

  /** Per-key capture (see Tool.capturesKey): a drag keeps the whole
   *  keyboard as before; the IDLE retype window takes only what a typed
   *  distance needs (`idleRetypeCapturesKey`). */
  capturesKey(key: string): boolean {
    if (this.capturingInput()) return true
    this._checkRetype()
    if (this.retype.status() === 'ended') return this.retype.endedCaptures(key)
    if (!this.retype.isOpen) return false
    return idleRetypeCapturesKey(key, this.typed, isLengthInputKey)
  }

  /** Quietly close the retype window and clear its entry (a pointer press, a
   *  tool switch). The host uses `endRetype` for Undo, Redo and deletes. */
  disarmRetype(): void {
    // The document changed since the last pick: what was memoized for this ray
    // describes the old model.
    if (this.retype.status() === 'ended') {
      this._idleTargetCache = null
      this._pickCache.clear()
    }
    this.retype.reset()
    this._retypeBlocked = null
    this._clearZero()
    if (this.stage.kind === 'idle' && (this.typed !== '' || this._endedText !== '')) {
      this.typed = ''
      this._endedText = ''
      this.onMeasurementCb('')
    }
  }

  /** The host disarms (Undo, Redo, delete): the window ends, and typed keys
   *  after it show blocked (D38). */
  endRetype(): void {
    if (this.stage.kind !== 'idle') return
    this._clearZero()
    this.retype.end()
    this._retypeBlocked = null
    if (this.typed !== '') {
      this.typed = ''
      this.onMeasurementCb('')
    }
  }

  /** A plugin hold blanks the measurement box: the text it showed goes too,
   *  so a later key cannot extend a value no one can see. The resize window
   *  stays as it was. */
  dropIdleEntry(): void {
    if (this.capturingInput()) return
    this._clearZero()
    this._retypeBlocked = null
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- key name, not copy
    if (this._endedText !== '') while (this.retype.endedKey('Backspace') !== null) { /* drain */ }
    this.typed = ''
    this._endedText = ''
  }

  /** The document changed: a window another write made stale ends now, with
   *  no key needed, and its measurement clears (D37 b). A drag's remembered
   *  verdict is about the old document, so the ghost is judged afresh. */
  onDocumentChanged(): void {
    if (this.stage.kind === 'dragging') this._rejudgeDrag()
    if (this.stage.kind !== 'idle' || !this.retype.check()) return
    this._clearZero()
    this.typed = ''
    this._endedText = ''
    this.onMeasurementCb('')
  }

  /** Key-time staleness (D37 a). A value half typed in the open window moves
   *  into the ended buffer, so the keys already typed are not lost. */
  private _checkRetype(): void {
    if (this.stage.kind !== 'idle' || !this.retype.check()) return
    this._clearZero()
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
    const blocked: BlockedEntry = { code: 'RetypeEnded', reason: t`Push/Pull already finished. Click to start again.` }
    this.onMeasurementCb(typedLengthReadout(text), { blocked })
  }

  // ── Typed zero (D43) ──

  private _clearZero(): void {
    if (this._zeroTimer !== null) clearTimeout(this._zeroTimer)
    this._zeroTimer = null
    this._zeroBlocked = false
    this._unreadableBlocked = false
  }

  /** The typed buffer reads as a distance under the tool's threshold. */
  private _typedIsZero(): boolean {
    const m = parseLengthToMeters(this.typed)
    return m !== null && Math.abs(m) < 1e-6
  }

  /** The typed buffer holds a number that cannot be read. */
  private _typedIsUnreadable(): boolean {
    return parseLengthToMeters(this.typed) === null && refusalFor(this.typed) !== null
  }

  /** A click, a pause, or Enter on an unreadable entry: red, nothing
   *  applied, and the pointer's depth does not stand in for it. */
  private _blockUnreadable(): void {
    if (this._zeroTimer !== null) clearTimeout(this._zeroTimer)
    this._zeroTimer = null
    this._unreadableBlocked = true
    this._emitTyped()
  }

  /** Show the typed buffer, red when it is a blocked zero. */
  private _emitTyped(): void {
    if (this._zeroBlocked) {
      const blocked: BlockedEntry = { code: 'TypedZeroDistance', reason: t`Type a distance other than 0.` }
      this.onMeasurementCb(this._typedReadout(), { blocked })
    } else if (this._unreadableBlocked) {
      const blocked: BlockedEntry = { code: 'TypedValueUnused', reason: unreadableEntry(this.typed) }
      this.onMeasurementCb(this._typedReadout(), { blocked })
    } else {
      this.onMeasurementCb(this._typedReadout())
    }
  }

  /** An edit: the red clears, and a zero goes red again after 500 ms with no
   *  key (`0` is a prefix of `0.5`). */
  private _typedEdited(): void {
    this._clearZero()
    this._emitTyped()
    if (this._typedIsZero() || this._typedIsUnreadable()) {
      this._zeroTimer = setTimeout(() => {
        this._zeroTimer = null
        if (this.typed === '') return
        if (this._typedIsZero()) this._blockZero()
        else if (this._typedIsUnreadable()) this._blockUnreadable()
      }, 500)
    }
  }

  /** Enter, or the pause, on a zero: red, no toast, nothing applied. */
  private _blockZero(): void {
    if (this._zeroTimer !== null) clearTimeout(this._zeroTimer)
    this._zeroTimer = null
    this._zeroBlocked = true
    this._emitTyped()
  }

  /**
   * Double-click repeats `lastCommittedDistance` on the clicked face/region
   * (SketchUp parity), honoring the same validity refusals as any other
   * commit (`_commit` already toasts a kernel refusal). The gesture's FIRST
   * click ran through the normal `onPointerDown` and picked/validated a
   * target into `this.stage` — the Viewport skips routing the second,
   * phantom pointerdown once a tool implements `onDoubleClick` (see the
   * Tool interface doc) — so this reuses that already-validated target
   * rather than re-picking. Always resets the phantom drag click one
   * started, so it never lingers as a stray in-progress gesture — except when
   * the repeated depth is blocked (see the last paragraph), where the drag
   * deliberately stays open.
   *
   * Returns `false` — falling through to the Viewport's default "enter
   * context" gesture, exactly PushPullTool's behavior before this method
   * existed — when there is nothing to repeat: no target was picked (an
   * ineligible-face click already toasted and stayed idle), or nothing has
   * been committed yet this tool activation. Once a repeat IS attempted,
   * returns `true` unconditionally (even on a refused commit) — a
   * double-click is a deliberate repeat attempt, not a fallback-worthy miss.
   *
   * The repeat is judged first, like any click: when the kernel says the
   * repeated depth cannot be built, nothing is committed and the drag the
   * first click opened stays open at that depth, its ghost in the blocked
   * color and the reason in the status line, for the person to back off.
   */
  onDoubleClick(_snap: Snap | null, _ray: Ray): boolean {
    const stage = this.stage
    this._hoverTarget = null
    if (stage.kind === 'dragging' && this._typedIsUnreadable()) {
      noteTypedAttempt()
      this._blockUnreadable()
      return true
    }
    this.typed = ''
    this._clearZero()
    this.onMeasurementCb('')

    if (stage.kind === 'dragging' && this.lastCommittedDistance !== null) {
      const repeat = this.lastCommittedDistance
      this.stage = { ...stage, distance: repeat }
      const blocked = this._verdictAt(repeat, false)
      if (blocked !== null) {
        this._blockedReason = blocked
        this._drawGhostPreview(stage.anchor, stage.target.normal, repeat)
        this._reportMeasurement(repeat)
        return true
      }
    }
    this.stage = { kind: 'idle' }
    this._blockedReason = null
    clearPreview(this.preview)

    if (stage.kind !== 'dragging' || this.lastCommittedDistance === null) {
      return false
    }
    this._commitAndArm(stage.target, this.lastCommittedDistance, stage.anchor)
    return true
  }

  /**
   * Idle hover only (design v1.1 Lane E "Push/Pull face-first"): constrain
   * the next snap query to the plane of the face/region under the cursor,
   * restricted to its `on-face` point (`facesOnly`). Without this,
   * inference's hard total rank order (`crates/inference` `rank_group`,
   * pinned by `inference_specs.rs:2569`) means a hover a few pixels from a
   * box corner resolves — and a drag from there would push/pull from —
   * that corner's `endpoint` chip instead of the face itself, since
   * `on-face` can never outrank a precise point kind. `SnapService.resolve`
   * honors `facesOnly` by replacing any non-`on-face` winner with the
   * `constraintPlane` ray intersection (kind `'plane'`), so the hover cue
   * is always the on-face dot under the cursor on the face that will
   * actually be pushed — no endpoint/midpoint/edge chip ever wins the pick.
   *
   * Mirrors `onPointerDown`'s two paths exactly, read-only — including its
   * FAIL-CLOSED rule: an INELIGIBLE face (grouped/instanced, hit but
   * rejected by `_isEligible`) offers no constraint at all, the same way
   * `onPointerDown` consumes that click with a toast rather than falling
   * through to Path B. Without this, a hover over a group's face would let
   * a sketch region BEHIND the group become the constraint plane, so the
   * hover cue would land on the ground plane through the solid instead of
   * showing nothing — a hover-time lie about what a click would do. Path A
   * (`pick_face` + the shared eligibility policy, memoized per ray via
   * `FacePickCache` like the draw tools) runs first; Path B
   * (`pick_sketch_region`, instance-scoped the same way, also memoized per
   * ray) only runs when Path A found NO face at all (`rawPickFor` null) —
   * never when it found one and rejected it. `null` — no constraint — once
   * a drag has anchored (`this.stage.kind !== 'idle'`): the drag itself
   * must keep `HARD_SNAP_KINDS` working unconstrained ("pull to that
   * edge"), and the anchor is already fixed by then regardless.
   */
  snapConstraint(ray?: Ray): SnapConstraint | null {
    if (this.stage.kind !== 'idle' || ray === undefined) return null
    const target = this._resolveIdleTarget(ray)
    // Nothing under the cursor, or a face the tool refuses: no constraint —
    // never a sketch region BEHIND a refused face (fail closed, see above).
    if (target === null || target.kind === 'refused') return null
    if (target.kind === 'face') {
      const a = this.wasmScene.face_plane(target.object, target.face)
      return {
        constraintPlane: { point: [a[0], a[1], a[2]], normal: [a[3], a[4], a[5]] },
        facesOnly: true,
      }
    }

    // A hovered sketch region: its own plane — in front of any face on the
    // ray, or the only thing on it.
    const plane = target.plane
    let point: [number, number, number] = [plane[0], plane[1], plane[2]]
    let normal: [number, number, number] = [plane[3], plane[4], plane[5]]
    const activeInstance = target.instance
    if (activeInstance !== null) {
      // A def-owned sketch's plane is DEFINITION-LOCAL (`sketch_plane` has
      // no `_in_instance` sibling) — map both the point (full affine) and
      // the normal (inverse-transpose of the linear part, via the same
      // `transformNormalThroughPose` helper `worldFaceNormal` above uses)
      // through the instance's real pose into world space.
      const pose = this.wasmScene.instance_pose(activeInstance)
      if (pose === undefined) return null
      point = applyAffine3x4(pose, point)
      const mappedNormal = transformNormalThroughPose(pose, normal)
      if (mappedNormal === null) return null
      normal = mappedNormal
    }
    return { constraintPlane: { point, normal }, facesOnly: true }
  }

  /**
   * The ONE decision about what a click at the idle cursor would act on,
   * shared by `snapConstraint`, `_updateHoverRefusal`/`hoverFace` and
   * `onPointerDown` so the hover and the click can never disagree (the
   * fail-closed comments above are the history of when they did):
   *
   * - Path A: the nearest eligible object face, routed through the plane's
   *   listing to the sub-face under the cursor (`_routeThroughListing`);
   * - Path B: a sketch region in front of any face on the ray, or alone
   *   (top level, or the entered instance's own def-owned sketches);
   * - `refused`: a face was hit and the tool will not act on it (grouped,
   *   component not open, out of scope, a sliver) — which CONSUMES the
   *   click, never falling through to Path B behind it;
   * - `null`: nothing under the cursor (or a stale handle).
   *
   * Memoized on the ray object, the editing scope and the pick policy, like
   * the picks beneath it, so the several callers per pointer event cost one
   * resolve.
   */
  private _resolveIdleTarget(ray: Ray): IdleTarget | null {
    const cached = this._idleTargetCache
    const activeInstance = this._activeInstance
    const gen = pickPolicyGeneration()
    // The Ctrl mode is part of the answer: a locked face refuses a push but
    // gives a new object (`_computeIdleTarget`).
    const asNew = this._makesNewObject()
    if (cached !== null && cached.ray === ray && cached.instance === activeInstance && cached.gen === gen && cached.asNew === asNew) {
      return cached.target
    }
    // A kernel throw propagates to the caller, as it did when each caller
    // made this decision itself (the hover refresh catches it; a click does
    // not).
    const target = this._computeIdleTarget(ray, activeInstance)
    this._idleTargetCache = { ray, instance: activeInstance, gen, asNew, target }
    return target
  }

  private _idleTargetCache: {
    ray: Ray
    instance: bigint | null
    gen: number
    asNew: boolean
    target: IdleTarget | null
  } | null = null

  /** Whether a face commit right now extrudes a NEW object (the Ctrl/Cmd
   *  mode) rather than pushing the face: never inside a component edit,
   *  where the commit falls back to an ordinary push (see `_commit`). */
  /** A drag that started on a locked face: a new object until it ends. */
  private _latchedNewObject(): boolean {
    return (
      this.stage.kind === 'dragging' &&
      this.stage.target.kind === 'face' &&
      this.stage.target.newObjectOnly === true &&
      this._activeComponent === null
    )
  }

  private _makesNewObject(): boolean {
    return this.extrudeAsNewMode && this._activeComponent === null
  }

  private _computeIdleTarget(ray: Ray, activeInstance: bigint | null): IdleTarget | null {
    // Path A's pick, memoized per ray by `FacePickCache` (faceDraw.ts, same
    // pattern as the draw tools). `pick_face` bypasses the drawing snap bias
    // toward vertices/edges, so it reliably returns the surface under the
    // cursor even when snap prefers a nearby endpoint.
    const eligible = this._pickCache.pickFor(this.wasmScene, ray, (object, instance) =>
      this._isEligible(object, instance))
    const raw = this._pickCache.rawPickFor(ray)
    // The region pick runs FIRST so a drawn region nearer the eye than the
    // face behind it takes the click (`regionInFrontOfFace`, GitHub issue
    // 13). Region extrusion is a top-level (or instance-context) act;
    // suppressed inside an OBJECT editing context (component-edit-parity.md
    // phase A2). `pick_sketch_region` resolves the smallest containing region
    // across ALL live sketches kernel-side; it only ever walks WORLD-tree
    // sketches, so an instance context calls the `_in_instance` sibling.
    const region = this._activeContext === null ? this._pickRegionFor(ray, activeInstance) : null
    // A locked thing (or a shape also used inside a locked group): OW-1.
    const locked = raw !== null ? lockHintForPick(this.wasmScene, raw.object, raw.instance, { shape: true }) : null
    // A locked face cannot be pushed, so drawing lying ON it is what the
    // cursor is on, as on a group's face: the free drawing a plane draft
    // leaves there (the locked Object takes no part in it) pulls into a new
    // Object of its own, whichever mode is on.
    const regionWins = regionInFrontOfFace(
      region,
      raw,
      eligible !== null && locked === null,
      this._regionInScope(region, activeInstance),
      eligible !== null && locked !== null,
    )

    if (raw !== null && !regionWins) {
      // A locked thing refuses before anything else: the line beside the
      // cursor and the click's toast both say "Locked", and the toast offers
      // Unlock (OW-1). Except a new object (Ctrl/Cmd) from a face the tool
      // could otherwise act on: it changes nothing that exists, as copying a
      // locked thing does not.
      if (locked !== null && !(this._makesNewObject() && eligible !== null)) {
        return { kind: 'refused', hint: locked.message, code: locked.code }
      }
      // Same face-eligibility policy as the draw tools (faceDraw.ts): at the
      // top level only PLAIN objects are directly push/pullable — faces
      // inside a group or component instance keep their explicit editing
      // step. Inside an editing context only that context's scope is
      // editable, so isolated editing can't disturb neighbors.
      if (eligible === null) {
        // FAIL CLOSED: an ineligible face CONSUMES the click. Falling
        // through to Path B would let a sketch region along the same ray (a
        // ground sketch behind the group — ordinary mid-modeling state)
        // silently start a drag and extrude geometry the user did not aim
        // at. Refuse explicably instead.
        return { kind: 'refused', hint: this._ineligibleFaceHint(raw.instance), code: EDIT_CONTEXT_HINT_CODE }
      }
      const object = eligible.object
      const instance = raw.instance
      // The face's plane lists what is drawn on it; the region under the
      // cursor says which face to push — or that the solid cannot hold it (a
      // pinch or sliver of an owned sketch).
      const routed = this._routeThroughListing(object, eligible.face, instance, ray)
      if (typeof routed === 'object') {
        return { kind: 'refused', hint: kernelErrorMessage(routed.refuse, ''), code: routed.refuse }
      }
      // `face_normal` answers in `object`'s own LOCAL frame — the instance
      // the face was actually picked THROUGH (`instance`, not necessarily
      // `this._activeInstance`: an injected eligibility predicate could in
      // principle allow a different one) carries the real, un-baked pose
      // that maps it into world space. `null` means a stale instance or a
      // degenerate mapped normal — treated exactly like a miss
      // (component-edit-parity.md phase A2).
      const normal = worldFaceNormal(this.wasmScene, object, routed, instance ?? null)
      if (normal === null) return null
      return { kind: 'face', object, face: routed, instance: instance ?? null, normal, locked: locked !== null }
    }

    // Path B: a sketch region — in front of any face on the ray, or the only
    // thing on it (bare ground, or no objects yet).
    if (region === null) return null
    // The kernel extrudes along the profile plane's own normal, so the drag
    // axis/ghost must match it (sketches on any plane — Phase 1). A stale
    // handle between the region pick and this query is a miss, not a
    // fallback to ground.
    const plane = this.wasmScene.sketch_plane(region.sketch)
    if (plane === undefined) return null
    let normal: [number, number, number] = [plane[3], plane[4], plane[5]]
    if (activeInstance !== null) {
      // A def-owned sketch's plane is DEFINITION-LOCAL — `sketch_plane` has
      // no `_in_instance` sibling, so the normal is pose-mapped here, as a
      // normal (the inverse transpose): square to the drawing as it stands
      // in the world under any scale, the axis the kernel measures the
      // extrusion's distance along.
      const pose = this.wasmScene.instance_pose(activeInstance)
      if (pose === undefined) return null
      const mapped = transformNormalThroughPose(pose, normal)
      if (mapped === null) return null
      normal = mapped
    }
    return {
      kind: 'region',
      sketch: region.sketch,
      region: region.region,
      instance: activeInstance,
      detached: region.detached,
      plane,
      normal,
    }
  }

  /**
   * The face to push/pull for a ray that struck `face` of `object`, resolved
   * through the plane's listing (unified drafting §4.6): the region under the
   * cursor names the face it lies over (`over.face`), so a region drawn on
   * the face pushes as its own sub-face whichever face the ray struck. A
   * region over the object with NO face (`over.face` null: a sliver the
   * solid cannot hold) answers `{ refuse: <code> }`: RegionSliver, or
   * RegionNotPushable by the listing's `over.why`. Free regions never
   * reach here — they resolve through Path B (`extrude_region`). Anything
   * the listing cannot say (no listing, no region under the ray, a stale
   * handle) leaves the struck face as it was.
   */
  private _routeThroughListing(
    object: bigint,
    face: bigint,
    instance: bigint | undefined,
    ray: Ray,
  ): bigint | { refuse: 'RegionSliver' | 'RegionNotPushable' } {
    let hit: ReturnType<typeof regionUnderRay> = null
    try {
      const ctx = ctxOfFace(this.wasmScene, object, face, instance ?? null)
      if (ctx !== null) hit = regionUnderRay(this.wasmScene as unknown as PlaneUnitsScene, ctx, ray, 0)
    } catch {
      return face
    }
    const over = hit?.region.over ?? null
    if (over === null || over.object !== object) return face
    if (over.face !== null) return over.face
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- kernel refusal codes, not copy
    return { refuse: over.why === 'sliver' ? 'RegionSliver' : 'RegionNotPushable' }
  }

  /**
   * Per-pointer-event `pick_sketch_region`/`pick_sketch_region_in_instance`
   * memo, mirroring `FacePickCache`'s ray-reference keying (faceDraw.ts) —
   * `snapConstraint`'s hover probe and `onPointerDown`'s commit are called
   * back-to-back by the Viewport with the SAME `Ray` object, so this keeps
   * Path B to one pick per ray too, not one from each caller. Keyed on the
   * active instance as well as the ray: a context change between two calls
   * that happen to share a (stale) ray reference must still re-pick.
   */
  private _regionPickCache: {
    ray: Ray
    instance: bigint | null
    /** `pickPolicyGeneration()` at pick time: a render-mode or editing-scope
     *  change invalidates the memo even when the ray is the same object. */
    gen: number
    region: RegionPick | null
  } | null = null

  /** `drawnRegionInScope` under this tool's own eligibility. */
  private _regionInScope(region: RegionPick | null, activeInstance: bigint | null): boolean | null {
    return drawnRegionInScope(this.wasmScene, region, activeInstance, (o, i) => this._isEligible(o, i))
  }

  private _pickRegionFor(ray: Ray, activeInstance: bigint | null): RegionPick | null {
    if (
      this._regionPickCache !== null &&
      this._regionPickCache.ray === ray &&
      this._regionPickCache.instance === activeInstance &&
      this._regionPickCache.gen === pickPolicyGeneration()
    ) {
      return this._regionPickCache.region
    }
    const region = pickDrawnRegion(this.wasmScene, ray, activeInstance)
    this._regionPickCache = { ray, instance: activeInstance, gen: pickPolicyGeneration(), region }
    return region
  }

  onPointerMove(snap: Snap | null, ray: Ray): void {
    this.lastSnap = snap

    if (this.stage.kind === 'dragging') {
      const { target, anchor } = this.stage
      const distance = this._axisDistance(snap, ray, anchor, target.normal)
      this.stage = { ...this.stage, distance }
      // Judge the depth a click (or, with a typed entry, Enter) would
      // commit now.
      this._blockedReason = this._verdictAtPending(snap, distance)
      this._drawGhostPreview(anchor, target.normal, this._ghostDepth(distance))
      this._reportMeasurement(distance)
    } else {
      this._updateHover(ray)
    }
    // The hovered face itself is lit by the viewport's FaceCueLayer from
    // `hoverFace()`; the snap marker (CueLayer) still shows the on-face point.
  }

  /** What the cursor is over while idle (`_resolveIdleTarget`), or null when
   *  nothing, or a gesture is in progress. */
  private _hoverTarget: IdleTarget | null = null

  /** The hovered face's refusal while idle (see `_updateHover`), or null
   *  when the cursor is over something the tool can act on, nothing, or a
   *  gesture is in progress. */
  private get _hoverRefusal(): string | null {
    return this._hoverTarget?.kind === 'refused' ? this._hoverTarget.hint : null
  }

  /** Cursor-side guidance (Tool.hoverHint): the same line the refused
   *  click would toast, shown while the face is merely hovered. */
  hoverHint(): string | null {
    if (this.stage.kind === 'dragging') {
      if (this._blockedReason !== null) return this._blockedReason
      return this._effects === null ? null : effectsPreviewText(this._effects)
    }
    if (this.stage.kind !== 'idle') return null
    return this._liveRetypeBlock() ?? this._hoverRefusal
  }

  /** The fillets the push of a face by `distance` removes or leaves plain,
   *  from the kernel's preview; null when it touches none. */
  private _blendEffectsAt(distance: number): BlendEffects | null {
    if (this.stage.kind !== 'dragging') return null
    const target = this.stage.target
    // A new object leaves the source, and its fillets, as they are.
    if (target.kind !== 'face' || this._ghostMakesNewObject() || target.newObjectOnly === true) return null
    if (Math.abs(distance) < 1e-6) return null
    try {
      const local = this._localDistance(target, distance)
      const preview = this.wasmScene.push_pull_blend_preview(target.objectHandle, target.faceHandle, local)
      try {
        const e = effectsOf(preview.removed_blends(), preview.converted_blends(), [], null)
        return e.removed.length === 0 && e.converted.length === 0 ? null : e
      } finally {
        preview.free()
      }
    } catch {
      // The push has no preview to give; the commit says what it says.
      return null
    }
  }

  /**
   * The face or region a click right now would act on (Tool.hoverFace), for
   * the viewport's face cue. Exactly the target `onPointerDown` commits to
   * (same `_resolveIdleTarget`), orange for a push/pull of the face's own
   * solid and blue for a new object (a free or detached region, or
   * extrude-as-new mode on a face). `null` while a gesture is in progress,
   * over nothing, or over a face the tool refuses (the cursor hint says why).
   */
  hoverFace(): HoverFace | null {
    if (this.stage.kind !== 'idle') return null
    const t = this._hoverTarget
    if (t === null || t.kind === 'refused') return null
    if (t.kind === 'region') {
      return {
        target: { kind: 'region', sketch: t.sketch, region: t.region, instance: t.instance },
        colorToken: PREVIEW_EXTRUDE_NEW_TOKEN,
      }
    }
    return {
      target: { kind: 'face', object: t.object, face: t.face, instance: t.instance },
      colorToken: this._makesNewObject()
        ? PREVIEW_EXTRUDE_NEW_TOKEN
        : PREVIEW_PUSHPULL_TOKEN,
    }
  }

  /**
   * The camera moved under a resting pointer (Tool.onViewChanged): re-aim
   * the hover at the ray now under it, or drop it when no ray can be aimed.
   */
  onViewChanged(ray: Ray | undefined): void {
    if (this.stage.kind !== 'idle') return
    if (ray === undefined) {
      this._hoverTarget = null
      this._lastHoverRay = null
      return
    }
    this._updateHover(ray)
  }

  /**
   * Resolves what the cursor is over, exactly as `onPointerDown` decides it
   * (the shared `_resolveIdleTarget`) — the same memoized picks and the same
   * region-in-front rule, so the hover never says one thing and the click
   * another. A component face hovered outside its edit session (the common
   * SketchUp-habit case: push on a copied component without entering it) is
   * what the refusal line exists for; a grouped face, an out-of-scope face
   * and a sliver get their own lines from the same resolver.
   */
  private _updateHover(ray: Ray): void {
    this._lastHoverRay = ray
    let next: IdleTarget | null
    try {
      next = this._resolveIdleTarget(ray)
    } catch {
      next = null
    }
    this._hoverTarget = next
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    // Any pointer action ends the retype window — the next push/pull begins.
    this.disarmRetype()
    // The click decides for itself (and re-toasts a refusal); a hover memo
    // left standing here would survive a double-click that opens the very
    // component it describes.
    this._hoverTarget = null
    this._lastHoverRay = null
    if (this.stage.kind === 'idle') {
      // What the cursor is over — the SAME decision the hover made for this
      // ray (`_resolveIdleTarget`; the Viewport calls `snapConstraint(ray)`
      // and this back-to-back with the identical `Ray`, so a click costs the
      // hover's picks and no more). A direct call with no prior hover for
      // this ray (every unit test) simply resolves fresh.
      const idle = this._resolveIdleTarget(ray)
      if (idle === null) return
      if (idle.kind === 'refused') {
        // The click is consumed with the explanation the hover already
        // showed. Nothing falls through to a sketch region behind it.
        this.onToast(idle.hint, idle.code)
        return
      }
      // The anchor is the (facesOnly) snap point — `snapConstraint` above
      // constrains every idle hover to this same face's (or region's) plane,
      // so `snap` is always on it by construction, never a ground hit through
      // the face. A null snap can no longer happen here in practice (the
      // constraint plane's ray intersection always produces one); ray-origin
      // is a defensive last resort only — see PushPullTool.test's "anchor
      // lies on the face plane" spec.
      const anchor: [number, number, number] = snap !== null ? [snap.x, snap.y, snap.z] : [...ray.origin]
      const target: PushPullTarget =
        idle.kind === 'face'
          ? { kind: 'face', objectHandle: idle.object, faceHandle: idle.face, normal: idle.normal, instance: idle.instance, ...(idle.locked ? { newObjectOnly: true } : {}) }
          : { kind: 'region', sketchHandle: idle.sketch, regionHandle: idle.region, normal: idle.normal, instance: idle.instance }

      this.typed = ''
      this._effects = null
      this._blockedReason = null
      this._throughMemo = null
      this._reach = null
      this.stage = { kind: 'dragging', target, anchor, distance: 0 }
      this._grabbedOutline = this._worldOutline(target)
    } else if (this.stage.kind === 'dragging') {
      // Second click: commit with current distance
      const { target, anchor, distance } = this.stage
      // The click uses the typed value, so one it leaves in the box was refused.
      noteTypedAttempt()
      if (this._typedIsUnreadable()) {
        this._blockUnreadable()
        return
      }

      // Final depth at the click — perpendicular to the face, projecting the
      // snapped reference point onto the axis when one is present (see
      // _axisDistance) so e.g. clicking an edge midpoint cuts to exactly that
      // depth rather than the cursor ray's diagonal closest-approach.
      const finalDistance = this._axisDistance(snap, ray, anchor, target.normal)
      const raw = finalDistance === 0 ? distance : finalDistance
      // While a number is typed, the click commits the typed value exactly
      // like Enter (the ghost and the cue already show the typed depth), the
      // pointer only signing it. A typed 0 (or less than the commit
      // threshold) is nothing typed: the click commits the pointer depth.
      const typedMeters = this.typed === '' ? null : parseLengthToMeters(this.typed)
      if (typedMeters !== null && Math.abs(typedMeters) >= 1e-6) {
        this.stage = { ...this.stage, distance: raw }
        this._commitTypedOrShowBlock(typedMeters)
        return
      }
      // A depth that follows the cursor (not borrowed from a hard snap)
      // commits the DISPLAYED distance through the typed path — sign rules
      // included — exactly as if typed. A hard-snap depth stays exact.
      const shown = displayedLength(Math.abs(raw))
      const viaTyped = !this._depthFromHardSnap(snap, anchor, target.normal) && shown > 0
      // A depth the kernel says cannot be built commits nothing: the drag
      // stays open, showing why, for the person to back off. Asked afresh
      // with the depth this click commits.
      const blocked = this._verdictAt(this._clickDepth(snap, raw), false)
      if (blocked !== null) {
        this.stage = { ...this.stage, distance: raw }
        this._blockedReason = blocked
        this._drawGhostPreview(anchor, target.normal, raw)
        return
      }
      this.stage = { kind: 'idle' }
      this._blockedReason = null
      this.typed = ''
      this._clearZero()
      clearPreview(this.preview)
      this.onMeasurementCb('')
      if (viaTyped) {
        this._commitFromTypedClick(target, raw, shown, anchor)
        return
      }
      this._commitAndArm(target, raw, anchor)
    }
  }

  /** Say why an entry holding a number could not be committed. */
  private _refuse(entry: string): void {
    const refusal = refusalFor(entry)
    if (refusal !== null) this.onToast(refusal)
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      this.cancel()
      return
    }

    // NB: the Ctrl/Cmd extrude-as-new toggle is NOT handled here — a bare
    // Control/Meta keydown reports ctrlKey/metaKey: true on itself, so the
    // Viewport's generic key path (gated on `!isMod`) never routes it to a
    // tool's onKey (same reason Scale's Ctrl center-anchor toggle and
    // Shift's axis lock each have their own listener). It arrives via
    // `toggleExtrudeAsNew()`, driven by a dedicated Ctrl/Cmd listener in the
    // Viewport.
    // ── Ended window: typed keys show blocked (D39) ──
    this._checkRetype()
    if (this.stage.kind === 'idle' && this.retype.status() === 'ended' && this.retype.endedCaptures(ev.key)) {
      this._showEnded(this.retype.endedKey(ev.key))
      return
    }

    // ── Idle retype window (see `RetypeSpec`) ──
    if (this.stage.kind === 'idle' && this.retype.isOpen && (this.capturesKey(ev.key) || extendsEntry(this.typed, ev.key))) {
      if (ev.key === 'Enter') {
        const buf = this.typed
        const meters = parseLengthToMeters(buf)
        const refusal = meters === null ? refusalFor(buf) : null
        if (refusal !== null) {
          this.onToast(refusal) // the entry stays, for Backspace to correct
          return
        }
        if (meters !== null && Math.abs(meters) < 1e-6) {
          this._blockZero() // the entry stays, for Backspace to correct
          return
        }
        // A retype the kernel says cannot be built changes nothing (no undo,
        // no push); the reason stays shown and the entry stays for Backspace.
        if (meters !== null && this._liveRetypeBlock() !== null) return
        this.typed = ''
        this._clearZero()
        this.onMeasurementCb('')
        if (meters !== null) this._retypeDistance(meters, buf)
        return
      }
      this.typed = typeInto(this.typed, ev.key, (b, k) => editLengthBuffer(b, k, getLengthUnit()))
      if (this.typed === '') {
        this._clearZero()
        this.onMeasurementCb('')
      } else {
        this._typedEdited()
      }
      // Judge the typed retype before Enter, as a drag's typed depth is. A
      // stale window is not judged: Enter will say it is stale.
      const meters = this.typed === '' ? null : parseLengthToMeters(this.typed)
      this._retypeBlocked = meters === null || !this.retype.isCurrent ? null : this._retypeVerdict(meters)
      return
    }

    if (this.stage.kind !== 'dragging') return

    // ── Numeric VCB ──
    if (ev.key === 'Enter') {
      const meters = parseLengthToMeters(this.typed)
      if (meters !== null && Math.abs(meters) < 1e-6) this._blockZero()
      else if (meters !== null) this._commitTypedOrShowBlock(meters)
      else if (this.typed !== '') {
        if (this._typedIsUnreadable()) this._blockUnreadable()
        this._refuse(this.typed)
      }
      return
    }

    // Feed length-input keys (digits, dot, minus, feet/inch/fraction marks,
    // explicit unit-suffix letters, Backspace) into the buffer.
    if (isEntryKey(this.typed, ev.key, isLengthInputKey)) {
      this.typed = typeInto(this.typed, ev.key, (b, k) => editLengthBuffer(b, k, getLengthUnit()))
      // Report the typed buffer as the measurement readout, tagged with the
      // current display unit so the user knows what they're typing in.
      this._typedEdited()
      // Ask about the depth Enter would commit, so a blocked one shows
      // before Enter; an empty entry goes back to the dragged depth.
      const { anchor, target, distance } = this.stage
      this._blockedReason = this._verdictAtPending(this.lastSnap, distance)
      this._drawGhostPreview(anchor, target.normal, this._ghostDepth(distance))
    }
  }

  /** The typed-buffer readout, suffixed for metric formats (imperial tokens
   * like `'`/`"` are already visible in the buffer itself). */
  private _typedReadout(): string {
    return typedLengthReadout(this.typed)
  }

  /**
   * Flip the durable extrude-as-new-object mode (SketchUp's Ctrl/Cmd "leave
   * original face", reinterpreted per the tool-parity design). A TAP toggle,
   * not hold: set it before starting a drag, or flip it mid-drag to change
   * what the NEXT click commits. Called by the Viewport's dedicated
   * Ctrl/Cmd listener on a clean tap of either key — see the onKey note
   * above for why this can't ride the generic key path. Autorepeat / the
   * combo-vs-tap distinction are the Viewport listener's concern.
   */
  toggleExtrudeAsNew(): void {
    // The flip still updates the mode (the indicator follows the key), but a
    // pull that began on a locked face is a new object to the end
    // regardless (`_latchedNewObject`): a push there would only be refused.
    this.extrudeAsNewMode = !this.extrudeAsNewMode
    this.onExtrudeAsNewModeChange(this.extrudeAsNewMode)
    // What the cursor rests on may answer differently now (a locked face
    // refuses a push but gives a new object): re-resolve it, so the hint
    // and face cue the Viewport re-reads next are this mode's.
    if (this.stage.kind === 'idle' && this._lastHoverRay !== null) this._updateHover(this._lastHoverRay)
    // Mid-drag, a new object from the face is never blocked and a push may
    // be: judge the same depth again under the new mode.
    if (this.stage.kind === 'dragging') {
      const { anchor, target, distance } = this.stage
      this._blockedReason = this._verdictAtPending(this.lastSnap, distance)
      this._drawGhostPreview(anchor, target.normal, this._ghostDepth(distance))
    }
  }

  /** The ray of the last idle hover, re-resolved when the mode flips. */
  private _lastHoverRay: Ray | null = null

  cancel(): void {
    this.retype.reset()
    this._retypeBlocked = null
    this._clearZero()
    this._endedText = ''
    this.stage = { kind: 'idle' }
    this.typed = ''
    this._effects = null
    this._blockedReason = null
    this._throughMemo = null
    this._reach = null
    clearPreview(this.preview)
    this.onMeasurementCb('')
    this.lastSnap = null
    this._idleTargetCache = null
    // A context change or tool switch arrives without a pointer move; the
    // hovered face's refusal would otherwise outlive the state it described
    // (the chip still saying "double-click it" over a face just entered).
    this._hoverTarget = null
    this._lastHoverRay = null
  }

  /** A document was loaded in place: the handles a drag or a memo holds name
   *  other things in the new one. */
  onDocumentReset(): void {
    this.cancel()
    this._clearPickMemos()
  }

  /** Undo/redo changed the model under this tool. A drag goes on when what
   *  it was started on is still there, judged afresh; otherwise it ends, as
   *  a click could only be refused. */
  onHistoryChanged(): void {
    this._clearPickMemos()
    if (this.stage.kind !== 'dragging') return
    const target = this._stillGrabbed(this.stage.target, this.stage.anchor)
    if (target === null) {
      this.cancel()
      return
    }
    this.stage = { ...this.stage, target }
    this._rejudgeDrag()
  }

  /** Drop the drag's remembered verdict and judge and draw the ghost again. */
  private _rejudgeDrag(): void {
    if (this.stage.kind !== 'dragging') return
    this._throughMemo = null
    this._reach = null
    const { anchor, target, distance } = this.stage
    this._blockedReason = this._verdictAtPending(this.lastSnap, distance)
    this._drawGhostPreview(anchor, target.normal, this._ghostDepth(distance))
  }

  private _clearPickMemos(): void {
    this._idleTargetCache = null
    this._regionPickCache = null
    this._pickCache.clear()
  }

  /** The dragged face's or region's outline at the first click (world), or
   *  null when it could not be read. */
  private _grabbedOutline: Float32Array | number[] | null = null

  private _worldOutline(target: PushPullTarget): Float32Array | number[] | null {
    try {
      const loop = target.kind === 'region'
        ? this.wasmScene.region_boundary(target.sketchHandle, target.regionHandle)
        : this.wasmScene.face_boundary(target.objectHandle, target.faceHandle)
      return target.instance !== null ? this._poseMapBoundary(loop, target.instance) : loop
    } catch {
      return null // a stale handle
    }
  }

  /** `target` if the thing grabbed at `anchor` is still there, else null. A
   *  region whose sketch was restored under a new handle is still there: it
   *  is found again at the anchor by its outline. */
  private _stillGrabbed(target: PushPullTarget, anchor: [number, number, number]): PushPullTarget | null {
    const before = this._grabbedOutline
    if (before === null) return target // nothing to judge by
    const now = this._worldOutline(target)
    if (now !== null) return stillUnderAnchor(before, now, anchor) ? target : null
    if (target.kind !== 'region') return null
    const hit = this._repickRegion(anchor, target.normal, target.instance)
    if (hit === null) return null
    const again: PushPullTarget = { ...target, sketchHandle: hit.sketch, regionHandle: hit.region }
    const outline = this._worldOutline(again)
    return outline !== null && sameOutline(before, outline) ? again : null
  }

  /** The pointer left the canvas: nothing is hovered (Tool.onPointerLeave). */
  onPointerLeave(): void {
    this._hoverTarget = null
    this._lastHoverRay = null
  }

  /** Commit the typed `meters` (Enter, or a click while a number is typed),
   *  unless the kernel says that depth cannot be built: then nothing is
   *  committed, the entry stays for Backspace to correct, and the block is
   *  shown (the pointer may have flipped the typed depth's sign since it was
   *  last judged). */
  private _commitTypedOrShowBlock(meters: number): void {
    if (this.stage.kind !== 'dragging') return
    if (Math.abs(meters) < 1e-6) {
      // Enter on a typed 0: nothing to build. The drag stays open, so a
      // click (for which a 0 is nothing typed) can still commit.
      this.onToast(t`Move more before committing push/pull`)
      return
    }
    const blocked = this._verdictAt(this._typedSigned(meters, this.stage.distance), false)
    if (blocked !== null) {
      this._blockedReason = blocked
      this._drawGhostPreview(this.stage.anchor, this.stage.target.normal, this._ghostDepth(this.stage.distance))
      return
    }
    this._commitFromTyped(meters)
  }

  /** The signed distance a typed `dist` commits with the live drag at
   *  `dragDistance` (the direction rule of `_commitFromTyped`). */
  private _typedSigned(dist: number, dragDistance: number): number {
    const sign = dist < 0 || dragDistance < -MIN_INWARD_DRAG_M ? -1 : 1
    return Math.abs(dist) * sign
  }

  /** The depth a click at `snap` would commit for the live drag depth
   *  `raw`: the displayed (rounded) length with the typed sign rule, or the
   *  exact depth of a hard snap (the click path in `onPointerDown`). */
  private _clickDepth(snap: Snap | null, raw: number): number {
    if (this.stage.kind !== 'dragging') return raw
    const { anchor, target } = this.stage
    const shown = displayedLength(Math.abs(raw))
    const viaTyped = !this._depthFromHardSnap(snap, anchor, target.normal) && shown > 0
    return viaTyped ? this._typedSigned(shown, raw) : raw
  }

  /** The depth the ghost shows: the typed depth while an entry holds a
   *  number (what Enter commits, and what its verdict is about), else the
   *  dragged one. */
  private _ghostDepth(distance: number): number {
    if (this.typed === '') return distance
    const meters = parseLengthToMeters(this.typed)
    return meters === null ? distance : this._typedSigned(meters, distance)
  }

  /** The verdict on what the person would commit now: the typed depth
   *  (signed by the pointer unless a minus was typed) when an entry holds a
   *  number, nothing while it holds none, else the click's depth. */
  private _verdictAtPending(snap: Snap | null, distance: number): string | null {
    if (this.typed !== '') {
      const meters = parseLengthToMeters(this.typed)
      return meters === null ? null : this._verdictAt(this._typedSigned(meters, distance), true)
    }
    return this._verdictAt(this._clickDepth(snap, distance), true)
  }

  /**
   * The kernel's verdict on pushing the dragged face by `distance` (world),
   * from its read-only dry run `push_pull_verdict`: the reason the push
   * cannot be built, or null. Only a push of the face's own solid is asked
   * about: a sketch region or a new object from the face makes no boolean
   * through the solid. A verdict that cannot be had never blocks.
   *
   * `memo`: a pointer move or an edit reuses this drag's verdict past the
   * reach (`_throughMemo`) instead of running the through boolean again; a
   * click or Enter asks afresh.
   */
  private _verdictAt(distance: number, memo: boolean): string | null {
    if (this.stage.kind !== 'dragging') return null
    const target = this.stage.target
    if (target.kind !== 'face' || this._ghostMakesNewObject() || target.newObjectOnly === true) return null
    if (Math.abs(distance) < 1e-6) return null
    const local = this._localDistance(target, distance)
    const sign = Math.sign(local)
    const held = this._throughMemo
    if (memo && held !== null && held.sign === sign && Math.abs(local) >= held.from - 1e-9) return held.reason
    const answer = this._askVerdict(target.objectHandle, target.faceHandle, local)
    if (answer === null) return null
    const { reason, from } = answer
    if (Number.isFinite(from)) this._reach = { sign, from }
    // The kernel names the depth past which the verdict cannot change.
    // A verdict without it (none known) is remembered only when blocked,
    // for deeper depths the same way.
    if (Number.isFinite(from)) {
      if (Math.abs(local) >= from - 1e-9) this._throughMemo = { sign, from, reason }
    } else if (reason !== null) {
      this._throughMemo = { sign, from: Math.abs(local), reason }
    }
    return reason
  }

  /** One `push_pull_verdict` call for `local` (the object's own units): the
   *  reason the push cannot be built (or null) and the depth from which the
   *  answer holds (`NaN` when not given); null when no verdict can be had,
   *  which never blocks. */
  private _askVerdict(object: bigint, face: bigint, local: number): { reason: string | null; from: number } | null {
    try {
      const verdict = this.wasmScene.push_pull_verdict(object, face, local)
      try {
        let reason: string | null = null
        if (verdict.blocked()) {
          const code = verdict.code()
          reason = code === undefined ? (verdict.reason() ?? null) : kernelErrorMessage(code, verdict.reason() ?? '')
        }
        const from = typeof verdict.same_from === 'function' ? verdict.same_from() : Number.NaN
        return { reason, from }
      } finally {
        verdict.free()
      }
    } catch {
      return null
    }
  }

  /**
   * The verdict on retyping the push just committed at the typed `meters`
   * (the retype window's sign rule): the reason it cannot be built, or
   * null. The retype undoes the commit and pushes the face again from where
   * it was; the document now holds the committed push, whose moved face is
   * that same face `spec.distance` along, so the kernel is asked about the
   * rest of the way from there (`signed - spec.distance`). A size that goes
   * all the way through is answered by the verdict cached before the first
   * commit (`RetypeSpec.through`), since a through cut leaves no face to
   * ask about. Only a push of the face's own solid is asked about; no
   * answer never blocks.
   */
  private _retypeVerdict(meters: number): string | null {
    const spec = this.retype.spec
    if (spec === null) return null
    const target = spec.target
    if (target.kind !== 'face' || spec.extrudeAsNew || target.newObjectOnly === true) return null
    const signed = (spec.distance < 0 ? -1 : 1) * meters
    const rest = signed - spec.distance
    if (Math.abs(signed) < 1e-6) return null
    // A size at or past the reach goes through: the verdict cached before
    // the first commit answers it (the committed document cannot).
    const through = spec.through
    if (through !== null) {
      const local = this._localDistance(target, signed)
      if (Math.sign(local) === through.sign && Math.abs(local) >= through.from - 1e-9) return through.reason
    }
    if (Math.abs(rest) < 1e-6) return null
    return this._askVerdict(target.objectHandle, target.faceHandle, this._localDistance(target, rest))?.reason ?? null
  }

  /** `localPerWorld` by face target: what a face's push last measured, kept
   *  for a retype after a through cut has taken the face away. */
  private _perWorld = new WeakMap<PushPullTarget, number>()

  /** A world push of `target`'s face as a length in the member's own frame,
   *  as `push_pull_in_component` maps it, for the dry run and the preview:
   *  the world length times `|M^-T n|` of the face's normal `n` through the
   *  instance's pose `M` (one over the scale when that is uniform). A world
   *  face, or a pose that cannot be read, is unscaled. */
  private _localDistance(target: PushPullTarget, distance: number): number {
    if (target.kind !== 'face' || target.instance === null) return distance
    const pose = this.wasmScene.instance_pose(target.instance)
    if (pose === undefined) return distance
    let normal: ArrayLike<number> | null = null
    try {
      normal = this.wasmScene.face_normal(target.objectHandle, target.faceHandle)
    } catch {
      // The face is gone; what it measured before still holds.
    }
    const measured = normal === null ? null : localPerWorld(pose, normal)
    if (measured !== null) this._perWorld.set(target, measured)
    return distance * (measured ?? this._perWorld.get(target) ?? 1)
  }

  /**
   * Commit from the typed VCB buffer. `dist` is a signed distance in meters,
   * already converted from the display unit — and `editLengthBuffer` keeps a
   * leading `-` as a sign, so `dist` is negative exactly when the user typed
   * one (e.g. `-0.5` → recess by 0.5).
   *
   * The typed value always supplies the MAGNITUDE. The DIRECTION follows a
   * fixed precedence, most deliberate signal first:
   *
   *   1. An explicit typed sign wins outright. A negative `dist` is the user
   *      spelling out "recess / push inward" — the single most deliberate
   *      signal there is — so it beats both the live drag and the outward
   *      default. Typing `-0.5` goes inward even mid-outward-drag.
   *   2. Otherwise (an unsigned, positive magnitude) the direction comes from
   *      the live drag, but only once the drag clears [`MIN_INWARD_DRAG_M`].
   *      Below that threshold the drag supplies no direction: with no
   *      meaningful drag — the user clicked a face or ground region and typed
   *      an exact distance — the ray-projected `distance` is essentially zero,
   *      and its raw sign can flip negative on nothing more than the ~1e-15 m
   *      low-bit wobble of the camera projection matrix (which varies per page
   *      load). So below the threshold we extrude OUTWARD along the face
   *      normal — the unambiguous intent of "type a distance and commit".
   *
   * The four cases: `0.5`+no-drag → out; `-0.5`+no-drag → in (recess);
   * `0.5`+inward-drag → in; `-0.5`+anything → in (explicit sign wins).
   */
  private _commitFromTyped(dist: number): void {
    if (this.stage.kind !== 'dragging') return
    const { target, distance, anchor } = this.stage

    // Inward when the user typed an explicit `-` (dist < 0), OR when a genuine
    // inward drag cleared the noise threshold; outward otherwise. The explicit
    // typed sign wins over the drag — a negative `dist` forces inward no matter
    // which way the live drag was pointing.
    const signed = this._typedSigned(dist, distance)

    this.stage = { kind: 'idle' }
    this._blockedReason = null
    this._hoverTarget = null
    this.typed = ''
    this._clearZero()
    clearPreview(this.preview)
    this.onMeasurementCb('')

    this._commitAndArm(target, signed, anchor)
  }

  /** The current editing context (component-edit-parity.md phase A1) — a
   *  single value replacing the old `_activeContext`/`_activeComponent`/
   *  `_contextScoped` duck-typed fields. The getters below preserve their
   *  exact old read semantics so the rest of this file is unchanged. */
  private _editContext: EditContext = { kind: 'top' }
  setEditContext(ctx: EditContext): void {
    if (editContextEq(ctx, this._editContext)) return
    this._editContext = ctx
    this.cancel()
  }

  /** The entered OBJECT id, or null — unchanged meaning from the old
   *  `_activeContext` field. When set, push/pull only acts on that object's
   *  faces (scoped editing). */
  private get _activeContext(): bigint | null {
    return this._editContext.kind === 'object' ? this._editContext.id : null
  }

  /** The entered component INSTANCE id, or null (component-edit-parity.md
   *  phase A2) — new: `extrude_region_in_instance` needs the instance (not
   *  just the definition) to map a region's birth through its pose. */
  private get _activeInstance(): bigint | null {
    return this._editContext.kind === 'instance' ? this._editContext.id : null
  }

  /** Optional richer eligibility, injected by the Viewport (which knows the
   *  full group/instance context path the tool can't see). Null = the shared
   *  default policy in faceDraw.ts. */
  private _faceEligible: FaceEligible | null = null
  setFaceEligibility(pred: FaceEligible | null): void {
    this._faceEligible = pred
    this._idleTargetCache = null
  }

  /** The draw tools' plain-object policy, applied to push/pull. The one
   *  tool-local addition: inside a component editing context (the Viewport
   *  pairs `setComponentContext` with its injected predicate in production)
   *  instanced picks are the editable set — the commit routes through
   *  `push_pull_in_component`. */
  private _isEligible(object: bigint, instance: bigint | undefined): boolean {
    if (this._faceEligible !== null) return this._faceEligible(object, instance)
    if (this._activeComponent !== null) return instance !== undefined
    return defaultFaceEligible(this.wasmScene, this._activeContext, object, instance)
  }

  /**
   * The component DEFINITION being edited (double-click into an instance),
   * or null; when set, push/pull routes face operations through
   * `push_pull_in_component` instead of `push_pull`. Unchanged meaning from
   * the old `_activeComponent` field (the definition handle from
   * `instance_def`, NOT the instance itself — `_activeInstance` above is the
   * new addition).
   */
  private get _activeComponent(): bigint | null {
    return this._editContext.kind === 'instance' ? this._editContext.component : null
  }

  /**
   * True while ANY editing context is entered — object, GROUP, or component.
   * Unchanged meaning from the old `_contextScoped` field. Affects only the
   * refusal hint's wording; eligibility itself comes from the injected
   * predicate, which already understands the full context path.
   */
  private get _contextScoped(): boolean {
    return this._editContext.kind !== 'top'
  }

  /** Why an ineligible face refused, phrased as the way in. Inside ANY
   *  editing context the refusal is the scope — the clicked face may not be
   *  in any group, and double-click can't enter an out-of-scope container
   *  from here, so 'step out' is the only honest guidance. At the top level
   *  (where plain objects always pass) an instanced pick belongs to a
   *  component and anything else was a grouped face. */
  private _ineligibleFaceHint(instance: bigint | undefined): string {
    return ineligibleFaceHint(
      t`Push/pull`,
      this._contextScoped || this._activeContext !== null || this._activeComponent !== null,
      instance,
      sessionIsOpen(this.wasmScene),
    )
  }

  /**
   * Signed perpendicular depth along the push axis. When the cursor is snapped
   * to a real reference (vertex / midpoint / edge / on-face point), project THAT
   * POINT onto the axis through `anchor` so the depth is the perpendicular
   * distance to it — e.g. snapping the midpoint of an object's vertical edge
   * pushes exactly half-way. Push/pull is always a straight move along the face
   * normal, so the diagonal distance to the reference is never what we want.
   * Falls back to the cursor ray's axis projection over empty space (no snap).
   * `normal` is unit (kernel face/profile normals are).
   */
  private _axisDistance(
    snap: Snap | null,
    ray: Ray,
    anchor: [number, number, number],
    normal: [number, number, number],
  ): number {
    // Only a DELIBERATE point inference (an endpoint / midpoint / edge / axis /
    // guide / intersection the user parked the cursor on) borrows its depth.
    // A bare `on-face` snap fires almost continuously during a drag — the cursor
    // is always over *some* face — so using it would kill the free drag and make
    // the depth jump to whatever face got snapped (e.g. the far/bottom wall).
    // Free drag (and on-face) follows the cursor ray projected onto the axis.
    if (snap !== null && HARD_SNAP_KINDS.has(snap.kind)) {
      const depth =
        (snap.x - anchor[0]) * normal[0] +
        (snap.y - anchor[1]) * normal[1] +
        (snap.z - anchor[2]) * normal[2]
      // A reference ON the face's own plane (its boundary edges, their
      // midpoints — see `COPLANAR_SNAP_EPS_M`) is not a depth at all; the
      // drag keeps following the cursor instead of collapsing to zero.
      if (Math.abs(depth) > COPLANAR_SNAP_EPS_M) return depth
    }
    return projectRayOntoAxis(ray.origin, ray.direction, anchor, normal)
  }

  /** True when `_axisDistance` took its depth from a hard snap (so the
   *  depth is a deliberate reference, not a free cursor position). */
  private _depthFromHardSnap(
    snap: Snap | null,
    anchor: [number, number, number],
    normal: [number, number, number],
  ): boolean {
    if (snap === null || !HARD_SNAP_KINDS.has(snap.kind)) return false
    const depth =
      (snap.x - anchor[0]) * normal[0] +
      (snap.y - anchor[1]) * normal[1] +
      (snap.z - anchor[2]) * normal[2]
    return Math.abs(depth) > COPLANAR_SNAP_EPS_M
  }

  /** The click commit of a free depth: `_commitFromTyped` with the shown
   *  magnitude, the live drag distance standing in for the stage's. */
  private _commitFromTypedClick(
    target: PushPullTarget,
    rawDistance: number,
    shown: number,
    anchor: [number, number, number],
  ): void {
    this.stage = { kind: 'dragging', target, anchor, distance: rawDistance }
    this._commitFromTyped(shown)
  }

  /** Commit through `_commit`, then open the retype window on the result
   *  (entry count measured from the history generation, so a through
   *  push/pull that records a boolean's steps retracts them all). */
  private _commitAndArm(target: PushPullTarget, distance: number, anchor: [number, number, number]): void {
    // The commit refreshes the document: that is not another write (D36).
    this.retype.ownWrite(() => {
      const through = this._throughVerdict(target, distance)
      const genBefore = this.wasmScene.history_generation()
      if (this._commit(target, distance)) {
        this.retype.armFrom({ target, distance, extrudeAsNew: this._makesNewObject(), anchor, through }, genBefore)
      }
    })
  }

  /** The blocked verdict on pushing `target` all the way through in the
   *  direction of `distance`, asked of the document before the commit (see
   *  `RetypeSpec.through`), or null. Asked at the reach this drag's verdicts
   *  reported (`_reach`), or taken from the drag's memo of it; nothing is
   *  cached when the reach is unknown or the through push is not blocked. */
  private _throughVerdict(target: PushPullTarget, distance: number): RetypeThrough | null {
    if (target.kind !== 'face' || this._makesNewObject() || target.newObjectOnly === true) return null
    const sign = Math.sign(this._localDistance(target, distance))
    if (sign === 0) return null
    const held = this._throughMemo
    if (held !== null && held.sign === sign) return held.reason === null ? null : { sign, from: held.from, reason: held.reason }
    const reach = this._reach
    if (reach === null || reach.sign !== sign) return null
    const reason = this._askVerdict(target.objectHandle, target.faceHandle, sign * reach.from)?.reason ?? null
    return reason === null ? null : { sign, from: reach.from, reason }
  }

  /**
   * Redo the push/pull just committed at |`d`| — the committed direction
   * for a positive value, the opposite for a negative one — through the
   * shared window (undo the commit, re-commit, roll back on refusal).
   */
  private _retypeDistance(d: number, typedText: string): void {
    const spec = this.retype.spec
    if (spec === null) return
    // A zero never gets here: Enter blocks it first (D43).
    if (Math.abs(d) < 1e-6) return
    const signed = (spec.distance < 0 ? -1 : 1) * d
    const outcome = this.retype.apply(
      (hot) => this._commitHot(hot, signed),
      (hot) => this._commitHot(hot, hot.distance),
      (hot) => ({ ...hot, distance: signed }),
    )
    if (outcome === 'stale') {
      // Found too late: the window is over and the text goes back (D41).
      let shown: string | null = null
      for (const ch of typedText) shown = this.retype.endedKey(ch)
      this._showEnded(shown)
    }
  }

  /** Lay the hot push/pull down at `distance`, under the Ctrl mode it was
   *  committed with. */
  private _commitHot(hot: RetypeSpec, distance: number): boolean {
    let target = hot.target
    if (target.kind === 'region') {
      // The retype's undo re-minted the sketch's edges, so the region under
      // the original click has a NEW handle: re-pick it there (a ray dropped
      // onto the plane at the anchor), exactly as the first click did.
      const fresh = this._repickRegion(hot.anchor, target.normal, target.instance)
      if (fresh === null) {
        this.onToast(t`Couldn't find the profile to redo the push/pull`)
        return false
      }
      target = { ...target, sketchHandle: fresh.sketch, regionHandle: fresh.region }
    }
    const prev = this.extrudeAsNewMode
    this.extrudeAsNewMode = hot.extrudeAsNew
    try {
      return this._commit(target, distance)
    } finally {
      this.extrudeAsNewMode = prev
    }
  }

  /** The sketch region under `anchor`, picked along −`normal` from just off
   *  the plane (instance-scoped like the first click's pick). */
  private _repickRegion(
    anchor: [number, number, number],
    normal: [number, number, number],
    instance: bigint | null,
  ): { sketch: bigint; region: bigint } | null {
    const hit = pickRegionAt(this.wasmScene, rayOntoPlaneAt(anchor, normal), instance)
    return hit === null ? null : { sketch: hit.sketchHandle, region: hit.regionHandle }
  }

  /** Whether `object` is a lone flat face (Model Health verdict `flat_sheet`,
   *  one face): a pane or a sign. A sheet of several faces (a region drawn on
   *  it, a triangulated panel) is not, since pulling one of its faces must
   *  not thicken the others; it gets the kernel's own answer. A failed
   *  diagnosis just means "not known to be one". */
  private _isFlatSheet(object: bigint): boolean {
    try {
      const rows = readHealthReport(this.wasmScene, 0, [object]).rows
      return rows.length === 1 && rows[0].verdict.kind === 'flat_sheet' && rows[0].faces === 1
    } catch {
      return false
    }
  }

  /** True when the kernel accepted the commit (false = refused, toasted). */
  private _commit(target: PushPullTarget, distance: number): boolean {
    if (Math.abs(distance) < 1e-6) {
      this.onToast(t`Move more before committing push/pull`)
      return false
    }

    try {
      if (target.kind === 'region') {
        // A def-owned region (component-edit-parity.md phase A2) births the
        // solid as a new DEFINITION member via `extrude_region_in_instance`
        // (seen by every instance at once), instead of a world Object.
        const objectId = target.instance !== null
          ? this.wasmScene.extrude_region_in_instance(
              target.instance,
              target.sketchHandle,
              target.regionHandle,
              distance,
            )
          : this.wasmScene.extrude_region(
              target.sketchHandle,
              target.regionHandle,
              distance,
            )
        this.onCommit(objectId)
      } else if (this._makesNewObject() || target.newObjectOnly === true) {
        // Ctrl/Cmd modifier (design tool-parity §2): extrude a NEW
        // coincident object from the clicked face instead of pushing/
        // pulling the source — SketchUp's "leave original face". Not
        // offered inside a component editing context: there the commit
        // falls back to the ordinary `push_pull_in_component` below. A face
        // picked through a placement (a linked copy at the top level) is a
        // member of its definition, so the new object is extruded there and
        // rides that placement's pose: it stands on the copy clicked, and
        // the set is untouched.
        const objectId = target.instance !== null
          ? this.wasmScene.extrude_face_as_new_object_in_instance(
              target.instance,
              target.objectHandle,
              target.faceHandle,
              distance,
            )
          : this.wasmScene.extrude_face_as_new_object(
              target.objectHandle,
              target.faceHandle,
              distance,
            )
        this.onCommit(objectId)
      } else if (this._isFlatSheet(target.objectHandle)) {
        // A lone flat surface (Model Health verdict `flat_sheet`) has no
        // solid to push or pull: pulling it gives a solid (design F7,
        // SketchUp's "pull a lone face, get a box"), out of the face's front
        // by the dragged distance. A bent or otherwise open object keeps the
        // kernel's ordinary refusal below.
        if (target.instance !== null) {
          this.wasmScene.thicken_sheet_in_instance(target.instance, target.objectHandle, distance)
          this.onSharedShapeEdit(target.instance)
        } else {
          this.wasmScene.thicken_sheet(target.objectHandle, 0, distance)
        }
        this.onCommit(target.objectHandle)
      } else {
        // Route through push_pull_in_component when the face was picked
        // through a component instance — `target.instance` (the instance the
        // ghost preview's pose came from), not necessarily `this._activeInstance`
        // (an injected eligibility predicate could in principle allow a
        // different one; same rationale as the `normal` lookup above).
        // `distance` is the WORLD drag distance the ghost swept; the kernel
        // maps it through `target.instance`'s pose (delta-review fix —
        // previously committed raw, diverging from the ghost on a scaled
        // instance).
        const report = target.instance !== null
          ? this.wasmScene.push_pull_in_component(
              target.instance,
              target.objectHandle,
              target.faceHandle,
              distance,
            )
          : this.wasmScene.push_pull(
              target.objectHandle,
              target.faceHandle,
              distance,
            )
        try {
          if (target.instance !== null) this.onSharedShapeEdit(target.instance)
          // A through-cut consumes the source object and replaces it with
          // one or more new objects; commit the first of those so selection/
          // highlight lands on real geometry instead of the now-gone source.
          if (report.is_through()) {
            const results = report.result_objects()
            this.onCommit(results.length > 0 ? results[0] : target.objectHandle)
          } else {
            this.onCommit(target.objectHandle)
          }
          const effects = effectsOf(report.removed_blends(), report.converted_blends(), [], null)
          const notice = effectsNoticeText(effects)
          if (notice !== null) this.onToast(notice)
        } finally {
          report.free()
        }
      }
      // Record on every successful commit, however it was invoked (drag,
      // typed Enter, or a double-click repeat) — a double-click always
      // repeats the MOST RECENT distance, chainable like SketchUp's.
      this.lastCommittedDistance = distance
      return true
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      const message = pushPullBlendMessage(code ?? '') ?? kernelErrorMessage(code ?? 'Unknown', rawMsg)
      this.onToast(message, code ?? undefined)
      return false
    }
  }

  /**
   * Report the live distance measurement while dragging.
   * When the user has typed something, that buffer (tagged with the display
   * unit) is the readout; otherwise show the signed live distance so a
   * recess (pushed inward) reads negative.
   */
  private _reportMeasurement(distance: number): void {
    if (this.typed !== '') {
      this._emitTyped()
      return
    }
    this.onMeasurementCb(formatLength(distance))
  }

  /** The ghost is blue ("a new object appears, nothing existing changes")
   *  in extrude-as-new mode and for every region target — a free sketch
   *  region always extrudes into a new object, whichever way it is pushed.
   *  Inside a component edit the Ctrl toggle's commit falls back to an
   *  ordinary push (see `_commit`), so the ghost stays on the push colors. */
  private _ghostMakesNewObject(): boolean {
    return this._makesNewObject() || this._latchedNewObject() || (this.stage.kind === 'dragging' && this.stage.target.kind === 'region')
  }

  private _drawGhostPreview(
    anchor: [number, number, number],
    normal: [number, number, number],
    distance: number,
  ): void {
    clearPreview(this.preview)
    this._effects = this._blendEffectsAt(distance)

    if (Math.abs(distance) < 1e-6) return

    // Prefer the live swept-solid ghost (the actual prism push/pull will
    // produce) — plain object/region AND in-instance targets alike
    // (component-edit-parity.md Finding 3: the in-instance path used to
    // fall straight to the bare arrow, the only visible difference from a
    // plain-object push/pull). `face_boundary`/`region_boundary` answer in
    // DEFINITION-local coordinates for a component member/def-owned sketch,
    // so `target.instance` (non-null there) maps the boundary through that
    // instance's pose into world space before building the ghost — the same
    // frame `_commit` already puts the actual solid in.
    if (this.stage.kind === 'dragging') {
      const { target } = this.stage
      try {
        const boundary = target.kind === 'region'
          ? this.wasmScene.region_boundary(target.sketchHandle, target.regionHandle)
          : this.wasmScene.face_boundary(target.objectHandle, target.faceHandle)
        const worldBoundary =
          target.instance !== null ? this._poseMapBoundary(boundary, target.instance) : boundary
        // A stale/unresolvable instance pose (rare: the instance vanished
        // mid-drag) degrades to the arrow rather than drawing a misplaced
        // ghost — `worldBoundary` is null exactly then.
        if (worldBoundary !== null) {
          // A new object (extrude-as-new mode, or any free-sketch region,
          // which always extrudes into a new object) tints the ghost blue
          // on both signs; a face push/pull keeps its orange add / red cut
          // look.
          const prism = buildSweptPrismPreview(
            worldBoundary,
            this._ghostSweep(target, normal),
            distance,
            this._blockedReason !== null
              ? cueColors().blocked
              : this._ghostMakesNewObject()
              ? readPreviewTint(PREVIEW_EXTRUDE_NEW_TOKEN, PREVIEW_EXTRUDE_NEW_FALLBACK)
              : distance > 0
                ? readPreviewTint(PREVIEW_PUSHPULL_TOKEN, PREVIEW_PUSHPULL_FALLBACK)
                : undefined,
          )
          if (prism !== null) {
            this.preview.add(prism)
            return
          }
        }
      } catch {
        // Stale handle mid-drag (e.g. the target object/sketch changed
        // underneath us) — fall through to the arrow, no toast.
      }
    }

    this._drawArrowFallback(anchor, normal, distance)
  }

  /**
   * How far the ghost's far side stands from its near side, per unit of
   * drag along `normal`. A region drawn inside a component grows straight in
   * the DEFINITION, so an uneven scale can lean it in the world: its sweep is
   * the drawing's own normal through the pose, long enough to rise one unit
   * along `normal`. Everything else sweeps along `normal` itself.
   */
  private _ghostSweep(target: PushPullTarget, normal: [number, number, number]): [number, number, number] {
    if (target.kind !== 'region' || target.instance === null) return normal
    const pose = this.wasmScene.instance_pose(target.instance)
    const plane = this.wasmScene.sketch_plane(target.sketchHandle)
    if (pose === undefined || plane === undefined) return normal
    const [nx, ny, nz] = [plane[3], plane[4], plane[5]]
    const lean = [0, 4, 8].map((r) => pose[r] * nx + pose[r + 1] * ny + pose[r + 2] * nz)
    const rise = lean[0] * normal[0] + lean[1] * normal[1] + lean[2] * normal[2]
    return rise > 1e-12 ? [lean[0] / rise, lean[1] / rise, lean[2] / rise] : normal
  }

  /**
   * Map a flat `[x0,y0,z0, x1,y1,z1, …]` boundary from DEFINITION-local
   * coordinates into WORLD space through `instance`'s current pose
   * (row-major 3×4 affine, the same convention `SceneRenderer`/the kernel
   * use everywhere else). Returns `null` for a stale/unknown instance so the
   * caller can fall back to the arrow instead of drawing a misplaced ghost.
   */
  private _poseMapBoundary(boundary: Float32Array | number[], instance: bigint): Float32Array | null {
    const pose = this.wasmScene.instance_pose(instance)
    if (pose === undefined) return null
    const n = Math.floor(boundary.length / 3)
    const out = new Float32Array(n * 3)
    for (let i = 0; i < n; i++) {
      const x = boundary[i * 3]
      const y = boundary[i * 3 + 1]
      const z = boundary[i * 3 + 2]
      out[i * 3] = pose[0] * x + pose[1] * y + pose[2] * z + pose[3]
      out[i * 3 + 1] = pose[4] * x + pose[5] * y + pose[6] * z + pose[7]
      out[i * 3 + 2] = pose[8] * x + pose[9] * y + pose[10] * z + pose[11]
    }
    return out
  }

  /**
   * Bare arrow + tip-cross preview — the original push/pull ghost. Used as a
   * fallback when the swept-prism ghost can't be built: inside a component
   * editing context (face_boundary is definition-local there, not world), or
   * when the boundary fetch fails (stale handle) or the prism is degenerate.
   */
  private _drawArrowFallback(
    anchor: [number, number, number],
    normal: [number, number, number],
    distance: number,
  ): void {
    const [ax, ay, az] = anchor
    const [nx, ny, nz] = normal

    const tip: [number, number, number] = [
      ax + nx * distance,
      ay + ny * distance,
      az + nz * distance,
    ]

    const pts = new Float32Array([ax, ay, az, ...tip])
    const geo = new THREE.BufferGeometry()
    geo.setAttribute('position', new THREE.BufferAttribute(pts, 3))
    const arrowColor = this._ghostMakesNewObject()
      ? readPreviewTint(PREVIEW_EXTRUDE_NEW_TOKEN, PREVIEW_EXTRUDE_NEW_FALLBACK)
      : readPreviewTint(PREVIEW_PUSHPULL_TOKEN, PREVIEW_PUSHPULL_FALLBACK)
    const mat = new THREE.LineBasicMaterial({
      color: arrowColor,
      depthTest: false,
    })
    const line = new THREE.LineSegments(geo, mat)
    line.renderOrder = 996
    this.preview.add(line)

    // Also render a small cross at the tip
    const s = 0.05
    const crossPts = new Float32Array([
      tip[0] - s, tip[1], tip[2],  tip[0] + s, tip[1], tip[2],
      tip[0], tip[1] - s, tip[2],  tip[0], tip[1] + s, tip[2],
    ])
    const crossGeo = new THREE.BufferGeometry()
    crossGeo.setAttribute('position', new THREE.BufferAttribute(crossPts, 3))
    const crossMat = new THREE.LineBasicMaterial({ color: arrowColor, depthTest: false })
    const cross = new THREE.LineSegments(crossGeo, crossMat)
    cross.renderOrder = 996
    this.preview.add(cross)
  }
}
