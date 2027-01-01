/**
 * SliceTool — Tools ▸ Slice: defines a cutting plane and commits a real
 * planar cut that splits the targeted solid into two independent watertight
 * Objects ( — the Fusion *Split Body* / Onshape *Split Part* / Blender
 * *Bisect* model). Re-joining afterward is an explicit Union — no special UI
 * here.
 *
 * Plane model (deliberately simpler than Protractor's, since Slice has no
 * apex/baseline/sweep gesture — just a single plane that follows the
 * cursor):
 *   - Idle: every pointer move recomputes the plane:
 *       - If the cursor is hovering a live world-Object face
 *         (`elementKind === 'face'`), the plane lays flat on that face
 *         (`scene.face_plane`) — the SketchUp/Fusion convention of offering
 *         "cut along this face" as the path of least resistance.
 *       - Otherwise, the normal is the **locked axis** (`lockedAxis`,
 *         default **Z** — the most common "horizontal slice" case,
 *         mirroring SketchUp's ground = blue plane default). Arrow keys
 *         cycle it (Right→X, Left→Y, Up/Down→Z, matching ProtractorTool's
 *         best-effort arrow↔axis mapping). This is the one way Slice
 *         differs from "always start unlocked": the contract calls for an
 *         axis-aligned-by-default plane, so there's no unlocked/neutral
 *         state — just whichever axis is currently selected.
 *   - The plane point follows the cursor's snapped position (so the preview
 *     quad visibly tracks the mouse); an optional typed VCB offset nudges
 *     that point along the normal (reusing `parseTypedLength`/
 *     `editLengthBuffer`, format-aware via `getLengthUnit` — same pattern as
 *     TapeMeasureTool/ProtractorTool).
 *   - Click (or Enter with a typed offset) commits: the **target solid** is
 *     whichever live world Object `pick_face` resolves under the same
 *     pointer event (tracked continuously on every move/down): a plain
 *     Object through `scene.slice_object(target, plane)`, a part of a
 *     placement through `scene.slice_def_member`. On success
 *     the **positive** piece (the first of the two returned handles) is
 *     selected via `onSliceCommitted`, mirroring how PushPullTool/runBoolean
 *     select their result so the scene reconciles/redraws/selects
 *     consistently with every other tool. On a thrown kernel error
 *     (`NotSolid`, `PlaneMissesSolid`, `Degenerate`, or a stale/unknown
 *     handle), a toast is shown via `kernelErrorMessage`/
 *     `parseKernelErrorCode`, mirroring `PushPullTool._commit`.
 *   - Esc cancels (no multi-stage gesture to unwind — just clears the
 *     preview and typed buffer).
 *   - A solid that cannot be cut from here (locked, outside what is being
 *     edited, inside a group or a component inside a component, not solid)
 *     draws the plane in the blocked color with the reason beside the
 *     cursor; a click or Enter repeats that reason and changes nothing.
 *   - A plane that would cut nothing on the solid under the cursor (the
 *     kernel's own verdict, `scene.slice_misses`) is drawn in the blocked
 *     color with a hint to type a distance; a click or Enter does nothing.
 *
 * Editing INSIDE a component instance's own definition (component-edit-
 * parity.md phase A2): a member's face becomes a legal slice target too —
 * `slice_def_member(instance, object, plane)` takes the plane in WORLD
 * space (same as the cursor-tracked plane below) and maps it through the
 * instance's pose⁻¹ kernel-side; both resulting pieces replace the member in
 * the SAME definition, seen by every instance at once. Only the ENTERED
 * instance's own members are in scope — a plain world object or a member of
 * some OTHER instance is not a target while editing this one (`_pickWorldObject`).
 *
 * A face reached through a placement (a component, linked copy or not) is a
 * target without entering it: it slices the shared shape with
 * `slice_def_member`, so every copy follows.
 *
 * Explicitly OUT of scope for this slice (deferrals):
 *   - Free (non-axis-aligned, non-face) plane orientation: / only
 *     calls for axis-aligned-or-on-a-face, so there's no "drag to rotate the
 *     plane" gesture here.
 *   - Multi-object slice (cutting every solid the plane passes through in
 *     one commit): the kernel surface `slice_object`/`slice_def_member` takes
 *     a single object handle, so this tool targets the one solid under the
 *     cursor, the same way Push/Pull targets the one face under the cursor.
 */

import { t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { Tool, Snap, EditContext, OnMeasurement } from './types'
import { editContextEq } from './types'
import type { Ray } from '../viewport/math'
import {
  screenConstantWorldHalf,
  screenConstantWorldHalfFromWorldPerPixel,
  tanHalfFovRad,
  legacyScreenConstantToPixels,
  LEGACY_REFERENCE_FOV_DEG,
  LEGACY_REFERENCE_VIEWPORT_HEIGHT_PX,
} from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import { editLengthBuffer, isLengthInputKey } from './moveInput'
import { extendsEntry, noteTypedAttempt, openEntryClass, typedEntryBlocked, typeInto, type EntryClass, typedLengthReadout } from './typedEntry'
import { parseTypedLength, getLengthUnit } from '../settings/units'
import { parseKernelErrorCode, kernelErrorMessage } from '../kernelErrors'
import { lockHintForPick, type LockHint } from '../lock/lockModel'
import { transformNormalThroughPose } from '../viewport/geoHelpers'
import { axisColorForDirection, axisColorsForTheme } from '../viewport/axisColors'
import { getResolvedTheme } from '../settings/theme'
import { EDIT_CONTEXT_HINT_CODE, ineligibleFaceHint, sessionIsOpen, type FaceEligible } from './faceDraw'
import { cueColors } from './FollowMeTool'

/** `placement` is set when the slice went through a linked copy: select that copy, not the shared part. */
export type OnSliceCommitted = (objectId: bigint, placement?: bigint) => void
export type OnToast = (message: string, code?: string) => void

/** Neutral (off-axis) preview color — matches Protractor/TapeMeasure's guide preview. */
const NEUTRAL_PREVIEW_COLOR = 0x9933cc
/** Local (pre-scale) half-extent of the preview quad; the group is uniformly
 * scaled each frame (updateDiskScale) so its on-screen size stays constant. */
const PLANE_BASE_HALF = 1
/**
 * Screen-constant preview-quad half-extent in pixels, fed to
 * `screenConstantWorldHalf` (`viewport/math.ts`) every frame in
 * `updateDiskScale` — replaces a former `worldHalf = PLANE_SCREEN_K *
 * cameraDistance` constant (K = 0.06) that baked `tan(fov/2)/viewportHeight`
 * into a single number and so drifted whenever the fov changed or the
 * viewport was resized. `legacyScreenConstantToPixels` converts that old K,
 * evaluated at the app's reference fov/viewport, into an equivalent pixel
 * size — unchanged from before at that baseline, and now ACTUALLY constant
 * everywhere else too (mirrors ProtractorTool/RotateTool's disk).
 */
const PLANE_SCREEN_PX = legacyScreenConstantToPixels(0.06, LEGACY_REFERENCE_FOV_DEG, LEGACY_REFERENCE_VIEWPORT_HEIGHT_PX)
/** Opacity of the translucent preview plane fill. */
const PLANE_FILL_OPACITY = 0.25
/** Axis-snap tolerance for coloring a face-laid plane: ~2°, as a cosine threshold. */
const AXIS_COLOR_TOL_DOT = Math.cos((2 * Math.PI) / 180)

type Axis = 0 | 1 | 2
const AXIS_NORMAL: Record<Axis, [number, number, number]> = {
  0: [1, 0, 0],
  1: [0, 1, 0],
  2: [0, 0, 1],
}

/** The solid under the cursor. `instance` is set when it was picked through
 *  a placement; `blocked` says why it cannot be cut from here. */
interface SliceTarget {
  object: bigint
  isMember: boolean
  instance: bigint | null
  blocked: LockHint | null
}

/** Why the preview plane is in the blocked color. */
function missHint(): string {
  return t`This cut would miss the solid. Type a distance; a minus sign goes the other way.`
}

function normalize(v: [number, number, number]): [number, number, number] | null {
  const len = Math.sqrt(v[0] * v[0] + v[1] * v[1] + v[2] * v[2])
  if (len < 1e-9) return null
  return [v[0] / len, v[1] / len, v[2] / len]
}

/**
 * Build two unit vectors (u, v) spanning the plane ⊥ `normal` — identical
 * construction to ProtractorTool's `planeBasis` (kept local; promoting it to
 * a shared helper is a nice-to-have, not required for this slice).
 */
function planeBasis(
  normal: [number, number, number],
): { u: [number, number, number]; v: [number, number, number] } {
  const [nx, ny, nz] = normal
  const ax = Math.abs(nx), ay = Math.abs(ny), az = Math.abs(nz)
  let seed: [number, number, number]
  if (ax <= ay && ax <= az) seed = [1, 0, 0]
  else if (ay <= ax && ay <= az) seed = [0, 1, 0]
  else seed = [0, 0, 1]

  const dot = seed[0] * nx + seed[1] * ny + seed[2] * nz
  const raw: [number, number, number] = [
    seed[0] - dot * nx,
    seed[1] - dot * ny,
    seed[2] - dot * nz,
  ]
  const u = normalize(raw) ?? [1, 0, 0]
  const v: [number, number, number] = [
    ny * u[2] - nz * u[1],
    nz * u[0] - nx * u[2],
    nx * u[1] - ny * u[0],
  ]
  return { u, v }
}

export class SliceTool implements Tool {
  readonly name = 'Slice'

  /** Live status-bar guidance (see Tool.statusHint). */
  statusHint(): string {
    const blocked = this.lastPickObject?.blocked
    if (blocked) return blocked.message
    if (this.misses) return missHint()
    return t`Click a solid to cut it along the plane — arrow keys aim the plane along an axis, hovering a face aligns to it, or type an offset.`
  }

  private preview: THREE.Group
  private wasmScene: WasmScene
  private onSliceCommitted: OnSliceCommitted
  private onToast: OnToast
  private onMeasurementCb: OnMeasurement

  /** VCB buffer — raw string being typed by the user (offset along the normal). */
  private typed: string = ''

  /** THREE.js mesh+outline group for the preview plane. */
  private previewPlane: THREE.Group | null = null

  /** World axis arrow keys cycle to (default Z). Used to seed a lock. */
  private lockedAxis: Axis = 2

  /** The pinned plane normal, or null to follow the hovered face / locked axis.
   * Set by **Shift** (locks the CURRENT plane — face or axis — the SketchUp
   * inference-lock convention, so an arbitrary face plane can be pinned) or by
   * an **arrow key** (locks the chosen axis). Persists across commits; cleared
   * by Esc. While set, the hovered face is ignored, so a cut plane stays put. */
  private lockedNormal: [number, number, number] | null = null

  /** Last-known plane point, following the cursor (pre-typed-offset). */
  private lastPoint: [number, number, number] | null = null
  /** Last-known plane normal: the locked axis, or a hovered face's normal. */
  private lastNormal: [number, number, number] = AXIS_NORMAL[2]
  /** World Object (or, inside an instance context, a def member) under the
   *  cursor via pick_face, or null if none/out-of-scope. Refreshed on every
   *  move/down. */
  private lastPickObject: SliceTarget | null = null
  /** The ray of the last pointer event, to pick again after a change. */
  private lastRay: Ray | null = null
  /** Whether the plane on show would cut nothing on `lastPickObject`. */
  private misses = false

  /** The current editing context (component-edit-parity.md phase A1). When
   *  it's an INSTANCE, a member face becomes a legal slice target, routed
   *  through `slice_def_member` (phase A2) — see the module doc. */
  private _editContext: EditContext = { kind: 'top' }
  setEditContext(ctx: EditContext): void {
    if (editContextEq(ctx, this._editContext)) return
    this._editContext = ctx
    this.cancel()
  }
  private get _activeInstance(): bigint | null {
    return this._editContext.kind === 'instance' ? this._editContext.id : null
  }

  /** Optional richer eligibility, injected by the Viewport (mirrors
   *  PushPullTool's `setFaceEligibility` — same `FaceEligible` shape, same
   *  `faceDrawEligible` predicate). Null = the tool-local policy in
   *  `_pickWorldObject` below, which only knows the entered-instance id, not
   *  an open explode session's object scope. Slice is one of the ops the
   *  kernel refuses when fed geometry OUTSIDE an open session
   *  (`ExplodeSessionScope`) — this hook is what lets a session's scoping
   *  reach it the same way it already reaches the draw tools/push-pull. */
  private _faceEligible: FaceEligible | null = null
  setFaceEligibility(pred: FaceEligible | null): void {
    this._faceEligible = pred
  }

  /** Whether a face reached through a placement may be sliced (the
   *  Viewport's rule: the placement must be directly selectable, not buried
   *  in a closed group or outside what is being edited). Null = any
   *  placement at the top level. */
  private _placementEligible: FaceEligible | null = null
  setPlacementEligibility(pred: FaceEligible | null): void {
    this._placementEligible = pred
  }

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    onSliceCommitted: OnSliceCommitted,
    onToast: OnToast,
    onMeasurement: OnMeasurement = () => { /* no-op */ },
  ) {
    this.wasmScene = wasmScene
    this.preview = previewGroup
    this.onSliceCommitted = onSliceCommitted
    this.onToast = onToast
    this.onMeasurementCb = onMeasurement
  }

  // ── Optional Tool interface extensions ─────────────────────────────────

  capturingInput(): boolean {
    // Only a typed offset is captured input. Everything else (Space, the tool
    // letters, bare digits that are not opening an offset) belongs to the
    // shortcut table, as with Tape Measure's idle buffer.
    return this.typed !== ''
  }

  /** Per-key capture: only a digit, `.`, `,` or `-` opens the offset buffer; once
   *  it is open, the full length grammar and Enter are Slice's. Arrows and
   *  Shift are not captured here: they reach `onKey` through the idle path. */
  capturesKey(key: string): boolean {
    if (this.typed !== '') return key === 'Enter' || isLengthInputKey(key)
    return /^[0-9.,-]$/.test(key)
  }

  typedEntryClass(): EntryClass | null {
    return openEntryClass(this.typed, 'length')
  }

  /** Report the typed buffer again, red when it cannot be read (ruling 6). */
  showTypedEntry(): void {
    if (this.lastPoint === null) this._reportTypedText()
    else this._refreshPreview()
  }

  /** The typed readout with no plane: red when it cannot be read. */
  private _reportTypedText(): void {
    const blocked = typedEntryBlocked(this.typed, 'length')
    if (blocked !== undefined) this.onMeasurementCb(this._typedReadout(), { blocked })
    else this.onMeasurementCb(this._typedReadout())
  }

  /**
   * A genuinely armed, Escape-cancelable gesture: the plane LOCK or a typed
   * offset (`onKey`'s Escape clears the buffer first, then lifts the lock,
   * matching this exactly). Consulted by the Viewport's `toolHasArmedGesture`
   * (component-edit-parity.md phase A2) so Escape can still pop the
   * edit-context path while Slice is merely hovering.
   */
  hasArmedGesture(): boolean {
    return this.lockedNormal !== null || this.typed !== ''
  }

  /** The cursor-side line while the plane would cut nothing. */
  hoverHint(): string | null {
    const blocked = this.lastPickObject?.blocked
    if (blocked && this.previewPlane !== null) return blocked.message
    return this.misses ? missHint() : null
  }

  /** The solid under a still cursor may have changed or gone: pick it again
   *  and judge the plane again. */
  onDocumentChanged(): void {
    if (this.lastRay !== null) this.lastPickObject = this._pickWorldObject(this.lastRay)
    if (this.previewPlane !== null) this._refreshPreview()
  }

  // ── Tool interface ──────────────────────────────────────────────────────

  onPointerMove(snap: Snap | null, ray: Ray): void {
    this.lastRay = ray
    this.lastPickObject = this._pickWorldObject(ray)
    if (snap === null) {
      // Over empty space: no solid, so nothing to say it would miss.
      if (this.previewPlane !== null) this._refreshPreview()
      return
    }

    this.lastPoint = [snap.x, snap.y, snap.z]
    this.lastNormal = this._resolveNormal(snap)
    this._refreshPreview()
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    this.lastRay = ray
    this.lastPickObject = this._pickWorldObject(ray)
    if (snap === null) return

    this.lastPoint = [snap.x, snap.y, snap.z]
    this.lastNormal = this._resolveNormal(snap)
    this._refreshPreview()
    // The click would use the typed offset: an unreadable one stays, red.
    if (this.typed !== '') {
      noteTypedAttempt()
      if (typedEntryBlocked(this.typed, 'length') !== undefined) {
        this.showTypedEntry()
        return
      }
    }
    this._commitAtCursor()
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      // First Esc clears a typed offset, then the plane lock (back to
      // follow-the-hovered-face mode); the next Esc (unlocked) cancels the tool.
      if (this.typed !== '') {
        this.typed = ''
        this.onMeasurementCb('')
        this._refreshPreview()
      } else if (this.lockedNormal !== null) {
        this.lockedNormal = null
        this._refreshPreview()
      } else {
        this.cancel()
      }
      return
    }

    // Shift toggles a plane lock on the CURRENT plane (face or axis) — the
    // SketchUp inference-lock convention, so an arbitrary (e.g. sloped face)
    // plane can be pinned. Guard autorepeat so a held Shift doesn't flicker.
    if (ev.key === 'Shift') {
      if (!ev.repeat) {
        this.lockedNormal = this.lockedNormal === null ? this.lastNormal : null
        this._refreshPreview()
      }
      return
    }

    if (
      ev.key === 'ArrowUp' || ev.key === 'ArrowDown'
      || ev.key === 'ArrowRight' || ev.key === 'ArrowLeft'
    ) {
      ev.preventDefault()
      if (ev.key === 'ArrowUp' || ev.key === 'ArrowDown') {
        this.lockedAxis = 2
      } else if (ev.key === 'ArrowRight') {
        this.lockedAxis = 0
      } else {
        this.lockedAxis = 1
      }
      // Pin to this axis and ignore the hovered face until Esc — otherwise the
      // plane flips to every face the cursor crosses, making an axis cut nearly
      // impossible to place.
      this.lockedNormal = AXIS_NORMAL[this.lockedAxis]
      this.lastNormal = AXIS_NORMAL[this.lockedAxis]
      this._refreshPreview()
      return
    }

    if (ev.key === 'Enter') {
      const meters = parseTypedLength(this.typed)
      if (meters !== null) this._commitFromTyped(meters)
      else if (this.typed !== '') {
        noteTypedAttempt()
        this.showTypedEntry()
      }
      return
    }

    // Only a digit, `.`, `,` or `-` opens the buffer (see `capturesKey`); a stray
    // letter or space reaching here with nothing typed is not input.
    if ((this.capturesKey(ev.key) && ev.key !== 'Enter') || extendsEntry(this.typed, ev.key)) {
      this.typed = typeInto(this.typed, ev.key, (b, k) => editLengthBuffer(b, k, getLengthUnit()))
      // The refresh reports the readout, with its verdict.
      if (this.lastPoint === null) this._reportTypedText()
      else this._refreshPreview()
    }
  }

  /** The typed-buffer readout, suffixed for metric formats (imperial tokens
   * like `'`/`"` are already visible in the buffer itself). */
  private _typedReadout(): string {
    return typedLengthReadout(this.typed)
  }

  cancel(): void {
    this.typed = ''
    this._clearPreview()
    this.lastPoint = null
    this.lockedNormal = null
    this.onMeasurementCb('')
  }

  /** Lighter reset after a successful slice: clears the typed buffer + preview
   * but KEEPS the plane lock, so consecutive cuts on the same locked plane don't
   * need the lock re-set (matches the Protractor's persist-across-commits). */
  private _resetAfterCommit(): void {
    this.typed = ''
    this._clearPreview()
    this.lastPoint = null
    this.onMeasurementCb('')
  }

  // ── Private helpers ─────────────────────────────────────────────────────

  /**
   * Resolve the live plane normal for a hover/click snap: the hovered live
   * world-Object face's plane normal if resolvable, else the locked axis.
   */
  private _resolveNormal(snap: Snap): [number, number, number] {
    // A held plane lock (Shift or arrow key) wins over the hovered face.
    if (this.lockedNormal !== null) return this.lockedNormal
    if (snap.elementKind === 'face' && snap.object !== undefined && snap.element !== undefined) {
      try {
        const plane = this.wasmScene.face_plane(snap.object, snap.element)
        let normal = normalize([plane[3], plane[4], plane[5]])
        // A face of a placement answers in the shape's own frame.
        if (normal !== null && snap.instance !== undefined) {
          const pose = this.wasmScene.instance_pose(snap.instance)
          normal = pose === undefined ? null : transformNormalThroughPose(pose, normal)
        }
        if (normal !== null) return normal
      } catch {
        // Not a live world-Object face (e.g. instanced geometry) — fall through.
      }
    }
    return AXIS_NORMAL[this.lockedAxis]
  }

  /** Resolve the slice target under the cursor via pick_face, with why it
   *  cannot be cut when it cannot. */
  private _pickWorldObject(ray: Ray): SliceTarget | null {
    const pick = this.wasmScene.pick_face(
      ray.origin[0], ray.origin[1], ray.origin[2],
      ray.direction[0], ray.direction[1], ray.direction[2],
    )
    if (pick === undefined) return null
    try {
      const object = pick.object()
      const instance = pick.instance()
      return {
        object,
        isMember: instance !== undefined,
        instance: instance ?? null,
        blocked: this._blocked(object, instance),
      }
    } finally {
      pick.free()
    }
  }

  /** Why the picked solid cannot be cut from here, or null when it can.
   *  Said before the click: the kernel is never left to refuse these. */
  private _blocked(object: bigint, instance: bigint | undefined): LockHint | null {
    // The lock on the placement or its shape, then the part's own.
    const locked =
      lockHintForPick(this.wasmScene, object, instance, { shape: true })
      ?? (instance !== undefined ? lockHintForPick(this.wasmScene, object, undefined) : null)
    if (locked !== null) return locked

    const activeInstance = this._activeInstance
    const scoped = this._editContext.kind !== 'top'
    const hint = (contextScoped: boolean, asInstance: bigint | undefined): LockHint => ({
      message: ineligibleFaceHint(t`Slice`, contextScoped, asInstance, this._sessionOpen()),
      code: EDIT_CONTEXT_HINT_CODE,
    })
    const refused = (code: 'GroupedOperand' | 'NotSolid'): LockHint => ({ message: kernelErrorMessage(code, ''), code })

    // What sits in a closed group inside the open one is in scope: the way in
    // is that group, not Esc.
    const inGroup = (): LockHint => ({
      message: ineligibleFaceHint(t`Slice`, false, undefined),
      code: EDIT_CONTEXT_HINT_CODE,
    })

    if (activeInstance !== null) {
      if (instance !== activeInstance) return hint(true, instance)
    } else if (instance !== undefined) {
      if (!this._placementSliceable(object, instance)) {
        if (scoped) return hint(true, instance)
        if (this._inGroupOfSession(2, instance)) return inGroup()
        // Buried in a closed group, the way in starts with the group.
        const grouped = !this._sessionOpen() && this._grouped(2, instance)
        return hint(false, grouped ? undefined : instance)
      }
    } else {
      // An injected predicate (an entered object, or an open session's
      // object scope) can reject a plain object — outside geometry must not
      // become a slice target.
      if (this._faceEligible !== null && !this._faceEligible(object, undefined)) {
        return !scoped && this._inGroupOfSession(0, object) ? inGroup() : hint(scoped, undefined)
      }
      // oxlint-disable-next-line lingui/no-unlocalized-strings -- a kernel error code, not copy
      if (this._grouped(0, object)) return refused('GroupedOperand')
    }
    // A part of a component nested inside the placed one is not this shape's
    // to cut.
    if (instance !== undefined && this._isNested(object, instance)) {
      return {
        message: ineligibleFaceHint(t`Slice`, false, instance),
        code: EDIT_CONTEXT_HINT_CODE,
      }
    }
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- a kernel error code, not copy
    return this._leaky(object) ? refused('NotSolid') : null
  }

  private _placementSliceable(object: bigint, instance: bigint): boolean {
    if (this._placementEligible !== null) return this._placementEligible(object, instance)
    if (this._editContext.kind !== 'top') return false
    if (this.wasmScene.session_stack().length === 0) return true
    // With a group or component open, only what is in it.
    try {
      return this.wasmScene.session_members()?.some((m) => m.kind === 'instance' && m.id === instance) ?? false
    } catch {
      return false
    }
  }

  private _sessionOpen(): boolean {
    try {
      return sessionIsOpen(this.wasmScene)
    } catch {
      return false
    }
  }

  /** Whether the node is inside a group that is a member of the open group or
   *  component. */
  private _inGroupOfSession(kind: number, id: bigint): boolean {
    try {
      const members = this.wasmScene.session_members() ?? []
      for (let g = this.wasmScene.node_parent(kind, id); g !== undefined; g = this.wasmScene.node_parent(1, g)) {
        const group = g
        if (members.some((m) => m.kind === 'group' && m.id === group)) return true
      }
    } catch {
      return false
    }
    return false
  }

  private _grouped(kind: number, id: bigint): boolean {
    try {
      return this.wasmScene.node_parent(kind, id) !== undefined
    } catch {
      return false
    }
  }

  private _isNested(object: bigint, instance: bigint): boolean {
    try {
      const owner = this.wasmScene.owner_definition(0, object)
      return owner !== undefined && owner !== this.wasmScene.instance_def(instance)
    } catch {
      return false
    }
  }

  private _leaky(object: bigint): boolean {
    try {
      return !this.wasmScene.object_solid(object)
    } catch {
      return false
    }
  }

  /** Effective plane point: lastPoint nudged along lastNormal by the typed offset, if any. */
  private _effectivePoint(): [number, number, number] | null {
    if (this.lastPoint === null) return null
    const offset = parseTypedLength(this.typed)
    if (offset === null) return this.lastPoint
    return [
      this.lastPoint[0] + this.lastNormal[0] * offset,
      this.lastPoint[1] + this.lastNormal[1] * offset,
      this.lastPoint[2] + this.lastNormal[2] * offset,
    ]
  }

  private _commitAtCursor(): void {
    const point = this._effectivePoint()
    if (point === null) return
    this._commit(point, this.lastNormal)
  }

  private _commitFromTyped(offsetMeters: number): void {
    if (this.lastPoint === null) return
    const point: [number, number, number] = [
      this.lastPoint[0] + this.lastNormal[0] * offsetMeters,
      this.lastPoint[1] + this.lastNormal[1] * offsetMeters,
      this.lastPoint[2] + this.lastNormal[2] * offsetMeters,
    ]
    this._commit(point, this.lastNormal)
  }

  /** Commit the slice at the given plane (point + normal) against `lastPickObject`. */
  private _commit(point: [number, number, number], normal: [number, number, number]): void {
    const target = this.lastPickObject
    if (target === null) {
      this.onToast(t`Hover a solid's face before slicing`)
      return
    }

    // Shown blocked already: say why again, change nothing.
    if (target.blocked !== null) {
      noteTypedAttempt()
      this.onToast(target.blocked.message, target.blocked.code)
      return
    }

    // Shown blocked already: nothing happens, and the next digit replaces
    // the typed value.
    if (this._misses(target, point, normal)) {
      noteTypedAttempt()
      return
    }

    const plane = new Float64Array([point[0], point[1], point[2], normal[0], normal[1], normal[2]])
    try {
      const results = target.isMember && target.instance !== null
        ? this.wasmScene.slice_def_member(target.instance, target.object, plane)
        : this.wasmScene.slice_object(target.object, plane)
      if (results.length > 0) {
        // Through a linked copy at the top level the pieces are parts of the
        // shared shape: hand back the copy that was picked.
        const throughCopy = target.isMember && target.instance !== null && this._activeInstance === null
        if (throughCopy) this.onSliceCommitted(results[0], target.instance ?? undefined)
        else this.onSliceCommitted(results[0])
      }
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      this.onToast(kernelErrorMessage(code ?? 'Unknown', rawMsg), code ?? undefined)
    }
    // Keep any plane lock so the next cut on the same plane needs no re-lock.
    this._resetAfterCommit()
  }

  /** The kernel's verdict: would slicing `target` by this plane cut nothing? */
  private _misses(
    target: SliceTarget,
    point: [number, number, number],
    normal: [number, number, number],
  ): boolean {
    try {
      return this.wasmScene.slice_misses(
        target.isMember && target.instance !== null ? target.instance : undefined,
        target.object,
        new Float64Array([...point, ...normal]),
      )
    } catch {
      // No verdict: the click asks the kernel and reports what it says.
      return false
    }
  }

  /**
   * Rebuild the preview plane (quad + outline) at the current effective
   * point/normal, colored by the normal's axis (or neutral purple off-axis —
   * e.g. a non-axis face lay-down), or in the blocked color when it would cut
   * nothing.
   */
  private _refreshPreview(): void {
    const point = this._effectivePoint()
    if (point === null) {
      this._clearPreview()
      return
    }
    const target = this.lastPickObject
    this.misses = target !== null && target.blocked === null && this._misses(target, point, this.lastNormal)
    this._buildPreviewPlane(point, this.lastNormal)
    this._reportOffsetOrTyped()
  }

  private _reportOffsetOrTyped(): void {
    const blocked = this.lastPickObject?.blocked
    if (this.typed === '') this.onMeasurementCb('')
    else if (typedEntryBlocked(this.typed, 'length') !== undefined) this._reportTypedText()
    else if (blocked) this.onMeasurementCb(this._typedReadout(), { blocked: { code: 'SliceBlocked', reason: blocked.message } })
    else if (!this.misses) this.onMeasurementCb(this._typedReadout())
    else this.onMeasurementCb(this._typedReadout(), { blocked: { code: 'PlaneMissesSolid', reason: missHint() } })
  }

  private _buildPreviewPlane(
    center: [number, number, number],
    normal: [number, number, number],
  ): void {
    this._disposePreview()

    const unitNormal = normalize(normal) ?? AXIS_NORMAL[2]
    const { u, v } = planeBasis(unitNormal)
    const match = axisColorForDirection(unitNormal, AXIS_COLOR_TOL_DOT, axisColorsForTheme(getResolvedTheme()))
    const axisColor = match !== null ? match.color : NEUTRAL_PREVIEW_COLOR
    const color = this.misses || this.lastPickObject?.blocked ? cueColors().blocked : axisColor

    // Quad corners in LOCAL space (offsets from the group origin along u/v); the
    // group is positioned at `center` and uniformly scaled per frame, so the
    // gizmo stays a constant on-screen size (see updateDiskScale).
    const corners: [number, number][] = [
      [-PLANE_BASE_HALF, -PLANE_BASE_HALF],
      [PLANE_BASE_HALF, -PLANE_BASE_HALF],
      [PLANE_BASE_HALF, PLANE_BASE_HALF],
      [-PLANE_BASE_HALF, PLANE_BASE_HALF],
    ]
    const toLocal = ([cu, cv]: [number, number]): [number, number, number] => [
      u[0] * cu + v[0] * cv,
      u[1] * cu + v[1] * cv,
      u[2] * cu + v[2] * cv,
    ]
    const worldCorners = corners.map(toLocal)

    // Fill: two triangles.
    const tri1 = [worldCorners[0], worldCorners[1], worldCorners[2]]
    const tri2 = [worldCorners[0], worldCorners[2], worldCorners[3]]
    const fillPts = new Float32Array(18)
    let i = 0
    for (const p of [...tri1, ...tri2]) {
      fillPts[i++] = p[0]
      fillPts[i++] = p[1]
      fillPts[i++] = p[2]
    }
    const fillGeo = new THREE.BufferGeometry()
    fillGeo.setAttribute('position', new THREE.BufferAttribute(fillPts, 3))
    const fillMat = new THREE.MeshBasicMaterial({
      color,
      transparent: true,
      opacity: PLANE_FILL_OPACITY,
      side: THREE.DoubleSide,
      depthTest: false,
    })
    const fillMesh = new THREE.Mesh(fillGeo, fillMat)

    // Outline: closed loop.
    const outlinePts = new Float32Array(12)
    i = 0
    for (const p of worldCorners) {
      outlinePts[i++] = p[0]
      outlinePts[i++] = p[1]
      outlinePts[i++] = p[2]
    }
    const outlineGeo = new THREE.BufferGeometry()
    outlineGeo.setAttribute('position', new THREE.BufferAttribute(outlinePts, 3))
    const outlineMat = new THREE.LineBasicMaterial({ color, depthTest: false })
    const outline = new THREE.LineLoop(outlineGeo, outlineMat)

    const group = new THREE.Group()
    group.add(fillMesh)
    group.add(outline)
    group.position.set(center[0], center[1], center[2])
    // Placeholder scale; updateDiskScale() corrects it from the camera distance
    // next frame (~4 m fallback so it's visible before the first scale tick,
    // evaluated at the reference fov/viewport).
    group.scale.setScalar(
      screenConstantWorldHalf(PLANE_SCREEN_PX, 4, tanHalfFovRad(LEGACY_REFERENCE_FOV_DEG), LEGACY_REFERENCE_VIEWPORT_HEIGHT_PX),
    )
    this.preview.add(group)
    this.previewPlane = group
  }

  /**
   * Keep the preview quad a constant on-screen size regardless of zoom, fov,
   * or viewport resize — called once per frame by the Viewport render loop
   * (feature-detected, same as ProtractorTool's disk), passing the camera's
   * position and a `worldPerPixel` callback derived from the active
   * `CameraRig` (see `ScaleTool.updateGripScale`'s doc comment for the shared
   * derivation). Projection-agnostic (docs/design/camera.md §1) — no longer
   * guarded to `PerspectiveCamera` only. No-op when no preview plane is shown.
   */
  updateDiskScale(camera: THREE.Camera, worldPerPixel: (dist: number) => number): void {
    if (this.previewPlane === null) return
    const dist = camera.position.distanceTo(this.previewPlane.position)
    const scale = screenConstantWorldHalfFromWorldPerPixel(PLANE_SCREEN_PX, worldPerPixel(dist))
    this.previewPlane.scale.setScalar(scale)
  }

  private _clearPreview(): void {
    this.misses = false
    this._disposePreview()
  }

  private _disposePreview(): void {
    if (this.previewPlane === null) return
    for (const child of this.previewPlane.children) {
      if (child instanceof THREE.Mesh || child instanceof THREE.LineLoop) {
        child.geometry.dispose()
        if (child.material instanceof THREE.Material) {
          child.material.dispose()
        }
      }
    }
    this.preview.remove(this.previewPlane)
    this.previewPlane = null
  }
}
