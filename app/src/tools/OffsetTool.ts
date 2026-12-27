/**
 * OffsetTool — SketchUp-style Offset: click a region of the drawing on a
 * solid's face, a sketch, or the ground, drag inward/outward to preview a
 * concentric copy of its boundary, click (or type an exact distance) to
 * commit.
 *
 * The plane is the drafting context (docs/design/unified-drafting.md): the
 * tool picks the plane under the cursor (the face struck, else the free
 * sketch's plane — the ground included), reads that plane's
 * `plane_units_json` listing, and works on the REGION the ray lands in. A
 * click ON a region's boundary edge (the fill pick is interior-only) resolves
 * the edge to the region it bounds, so one click on an edge OR the interior
 * starts the gesture.
 *
 * Gesture:
 *   1. Idle: hover; first click picks the region under the cursor.
 *   2. Drag: the cursor's position on the region's plane sets a SIGNED
 *      distance — negative inside the boundary (inset), positive outside
 *      (outset). The ghost is the kernel's exact offset of the region
 *      (`offset_region_preview`); an impossible distance (collapse) shows none.
 *   3. Second click (or a typed distance + Enter) commits ONE draft on the
 *      region's context: `draft_offset_region(regionKey, distance)` — one
 *      undo step, on faces and on the ground alike. An outward offset past a
 *      face's edge is accepted: the loop splits into a face part and a free
 *      part. Concentric circles keep their analytic claim in the kernel.
 *   4. Esc cancels.
 *
 * The kernel owns truth: nothing partial ever reaches it, and every commit
 * is a single draft. Typed kernel errors surface as toasts.
 */

import { t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { Tool, Snap, EditContext, OnMeasurement, BlockedEntry } from './types'
import { editContextEq } from './types'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import { rayPlaneIntersect, type V3 } from '../viewport/geoHelpers'
import { parseKernelErrorCode, kernelErrorMessage } from '../kernelErrors'
import { editLengthBuffer, isLengthInputKey } from './moveInput'
import { extendsEntry, isEntryKey, refusalFor, typeInto, unreadableEntry, noteTypedAttempt } from './typedEntry'
import { RetypeWindow, idleRetypeCapturesKey } from './retypeWindow'
import { displayedLength } from './displayedValue'
import { formatLength, parseLengthToMeters, getLengthUnit, typedLengthReadout } from '../settings/units'
import { makeFatSegments, disposeFatSegments, PREVIEW_LINE_STYLE } from '../viewport/fatLine'
import { markSessionGhost } from './transformPreview'
import { signedOffsetDistance, decodeOffsetLoops, loopToSegmentPairs } from './offsetMath'
import { runDraft, refreshAfterDraft } from './draftCommit'
import { lockHintForPick } from '../lock/lockModel'
import { defaultFaceEligible, ineligibleFaceHint, sessionIsOpen, EDIT_CONTEXT_HINT_CODE, type FaceEligible } from './faceDraw'
import { ctxOfFace, ctxOfSketchUnits, keyToId, type PlaneUnitsScene } from './planeUnits'
import {
  readPreviewTint,
  PREVIEW_DETACHED_TOKEN,
  PREVIEW_DETACHED_FALLBACK,
  PREVIEW_DRAW_JOINED_TOKEN,
  PREVIEW_DRAW_JOINED_FALLBACK,
} from './previewTint'
import { cueColors } from './FollowMeTool'
import { regionUnderRay, regionOfFreeProfile, regionOfSegment, type PickedRegion } from './regionPick'
import { sketchPickRadius } from './pickPolicy'
import { regionInFrontOfFace } from './PushPullTool'
import { drawnRegionInScope, pickDrawnRegion } from './drawnRegionPick'

/** Snap kinds whose point is a deliberate reference for the offset distance
 * (mirrors PushPull's set). `on-face` is excluded: it fires continuously
 * during a drag and would hijack the free drag. */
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
  'on-axis',
])

/** The region an offset works on: the plane context it lies in (the exact
 *  string `plane_units_json` listed it under), its listing key, and whether
 *  it lies over a solid's face (an offset there defaults inward). */
export interface OffsetTarget {
  ctx: string
  regionKey: string
  onFace: boolean
}

/** The distance of the one-time probe for a blocked region (the refusal
 *  does not depend on it). */
const PROBE_DISTANCE = 0.01

/** World tolerance, as a fraction of the ray depth, within which a click
 *  counts as ON a drawn boundary line (about eight pixels at the default
 *  view). */
const EDGE_PICK_FRACTION = 0.01

export type OnOffsetCommit = (target: OffsetTarget) => void
export type OnFaceImprint = (objectId: bigint) => void
export type OnToast = (message: string, code?: string) => void

type Stage =
  | { kind: 'idle' }
  | {
      kind: 'dragging'
      target: OffsetTarget
      /** The target's outer boundary loop, flat [x,y,z,…] world coords. */
      boundary: Float32Array
      /** The region's rings (world), for the ghost loop. */
      region: PickedRegion
      /** The target plane (drag constraint + distance measurement). */
      planePoint: V3
      planeNormal: V3
      /** Last computed signed distance (negative = inward), or `null` while
       * the cursor has no in-plane position (fresh anchor, or a ray past the
       * plane's horizon) — a click then commits nothing. */
      distance: number | null
      /** The last VALID signed distance seen this drag: an off-plane
       * excursion nulls `distance` but never this, so typed entry keeps the
       * user's established inward/outward direction (the CircleTool
       * precedent of caching the last valid cursor). Click commits never
       * read it — only typed entry does, for its sign. */
      lastValidDistance: number | null
      /** Why the kernel cannot offset this region at any distance
       * (`RegionTouchesHole`), or null. Asked once at the pick: the refusal
       * does not depend on the distance. */
      blocked: string | null
    }

/**
 * The offset just committed, kept in a `RetypeWindow` (retypeWindow.ts) so
 * a distance typed AFTER the commit click redoes it at that distance — a
 * positive value keeps the committed inward/outward direction, a negative
 * one flips it.
 */
type RetypeSpec = { target: OffsetTarget; distance: number }

type FacePick = NonNullable<ReturnType<WasmScene['pick_face']>>

export class OffsetTool implements Tool {
  readonly name = 'Offset'
  /** Click-drag-release works as well as click-click (Tool.dragCommits). */
  readonly dragCommits = true

  /** Live status-bar guidance for the current stage (see Tool.statusHint). */
  statusHint(): string {
    // A face Offset cannot cut explains itself while hovered (the same line
    // the refused click toasts) — Push/Pull's posture.
    if (this.stage.kind === 'idle' && this._hoverRefusal !== null) return this._hoverRefusal
    // A region the kernel cannot offset says why while its red ghost shows.
    if (this._redReason !== null) return this._redReason
    if (this.stage.kind === 'idle' && this.retype.isOpen) {
      return t`Type an exact distance to redo the offset you just made — or click another face or profile.`
    }
    return this.stage.kind === 'idle'
      ? t`Click a face or a closed profile to offset its boundary.`
      : t`Drag inward or outward, click to commit — or type an exact distance.`
  }

  /** The hovered face's refusal while idle (see `_updateHoverRefusal`). */
  private _hoverRefusal: string | null = null

  /** Cursor-side guidance (Tool.hoverHint). */
  hoverHint(): string | null {
    if (this._redReason !== null) return this._redReason
    return this.stage.kind === 'idle' ? this._hoverRefusal : null
  }

  /** The blocked reason while the red ghost is on screen, else null. Set by
   *  `_drawPreview`, cleared with the preview. */
  private _redReason: string | null = null

  /** The pointer left the canvas: nothing is hovered (Tool.onPointerLeave). */
  onPointerLeave(): void {
    this._hoverRefusal = null
  }

  /** Why a component member's face refuses Offset — the click's toast and
   *  the hover's line, one wording. */
  private _componentFaceHint(): string {
    return t`Offset can’t cut a component’s member face yet — try a sketch region instead, or explode the instance.`
  }

  private _ineligibleFaceHint(instance: bigint | undefined): string {
    return ineligibleFaceHint(
      t({ context: 'tool', message: 'Offset' }),
      this._editContext.kind !== 'top',
      instance,
      sessionIsOpen(this.wasmScene),
    )
  }

  /**
   * Resolves whether the face under `ray` would refuse a click, deciding
   * exactly as `_pickTarget` does (same pick, same `_faceRefusal`, same
   * region-in-front rule), so the hover never says one thing and the click
   * another.
   */
  private _updateHoverRefusal(ray: Ray): void {
    let next: string | null = null
    const pick = this.wasmScene.pick_face(
      ray.origin[0], ray.origin[1], ray.origin[2],
      ray.direction[0], ray.direction[1], ray.direction[2],
    )
    if (pick !== undefined) {
      try {
        const refusal = this._faceRefusal(pick.object(), pick.instance())
        if (refusal !== null && !this._regionInFront(ray, pick)) next = refusal.message
      } catch {
        next = null
      } finally {
        pick.free()
      }
    }
    this._hoverRefusal = next
  }

  /** Why Offset will not act on a picked face, or null. A locked thing
   *  refuses first, with the Unlock button (OW-1). A component member's face
   *  and a face inside a group (not entered) or outside the editing scope get
   *  a hint, whatever the context, never a silent no-op. */
  private _faceRefusal(object: bigint, instance: bigint | undefined): { message: string; code: string } | null {
    const locked = lockHintForPick(this.wasmScene, object, instance, { shape: true })
    if (locked !== null) return locked
    if (instance !== undefined) return { message: this._componentFaceHint(), code: EDIT_CONTEXT_HINT_CODE }
    if (!this._isEligible(object, instance)) {
      return { message: this._ineligibleFaceHint(instance), code: EDIT_CONTEXT_HINT_CODE }
    }
    return null
  }

  /** Whether a drawn region under `ray` takes the click over the face picked
   *  on it, by Push/Pull's own rule. */
  private _regionInFront(ray: Ray, face: FacePick): boolean {
    if (this._activeContext !== null) return false
    const region = pickDrawnRegion(this.wasmScene, ray, this._activeInstance)
    if (region === null) return false
    const object = face.object()
    const instance = face.instance()
    const eligible = this._isEligible(object, instance)
    const locked = lockHintForPick(this.wasmScene, object, instance, { shape: true }) !== null
    return regionInFrontOfFace(
      region,
      { object, face: face.face(), instance, depth: face.depth() },
      eligible && !locked,
      drawnRegionInScope(this.wasmScene, region, this._activeInstance, (o, i) => this._isEligible(o, i)),
      eligible && locked,
    )
  }

  private stage: Stage = { kind: 'idle' }
  private preview: THREE.Group
  private wasmScene: WasmScene
  private onCommit: OnOffsetCommit
  private onFaceImprint: OnFaceImprint
  private onToast: OnToast
  private onMeasurementCb: OnMeasurement

  /** VCB buffer — raw string being typed by the user. */
  private typed: string = ''

  /** The text of the ended window's buffer, as last shown (the buffer itself
   *  lives in `retype`). Non-empty only in the `ended` state (D39). */
  private _endedText: string = ''
  /** True while the typed buffer shows red as a zero distance (D43). */
  private _zeroBlocked = false
  /** True while the typed buffer shows red as unreadable. */
  private _unreadableBlocked = false
  private _zeroTimer: ReturnType<typeof setTimeout> | null = null

  /** The offset just committed, redoable at a typed distance until the next
   *  pointer action, Escape, tool switch, or other document mutation (see
   *  `RetypeSpec` and retypeWindow.ts). */
  private readonly retype: RetypeWindow<RetypeSpec>

  /** The snap last seen on hover (CueLayer reads it). */
  lastSnap: Snap | null = null

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    onCommit: OnOffsetCommit,
    onToast: OnToast,
    onFaceImprint: OnFaceImprint,
    onMeasurement: OnMeasurement = () => { /* no-op */ },
  ) {
    this.wasmScene = wasmScene
    this.preview = previewGroup
    this.onCommit = onCommit
    this.onToast = onToast
    this.onFaceImprint = onFaceImprint
    this.onMeasurementCb = onMeasurement
    this.retype = new RetypeWindow(wasmScene, { buffer: isLengthInputKey })
  }

  // ── Optional Tool interface extensions ────────────────────────────────────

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
    this.retype.reset()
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
    // oxlint-disable-next-line lingui/no-unlocalized-strings -- key name, not copy
    if (this._endedText !== '') while (this.retype.endedKey('Backspace') !== null) { /* drain */ }
    this.typed = ''
    this._endedText = ''
  }

  /** The document changed: a window another write made stale ends now, with
   *  no key needed, and its measurement clears (D37 b). */
  onDocumentChanged(): void {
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
    const blocked: BlockedEntry = { code: 'RetypeEnded', reason: t`Offset already finished. Click to start again.` }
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
      this.onMeasurementCb(typedLengthReadout(this.typed), { blocked })
    } else if (this._unreadableBlocked) {
      const blocked: BlockedEntry = { code: 'TypedValueUnused', reason: unreadableEntry(this.typed) }
      this.onMeasurementCb(typedLengthReadout(this.typed), { blocked })
    } else {
      this.onMeasurementCb(typedLengthReadout(this.typed))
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

  capturingInput(): boolean {
    return this.stage.kind === 'dragging'
  }

  /** While dragging, lock snapping to the target plane so the cursor never
   * snaps through the solid to occluded geometry (the CircleTool pattern). */
  snapConstraint(): {
    constraintPlane?: { point: V3; normal: V3 }
  } | null {
    if (this.stage.kind !== 'dragging') return null
    return {
      constraintPlane: { point: this.stage.planePoint, normal: this.stage.planeNormal },
    }
  }

  /** The current editing context (component-edit-parity.md phase A1). The
   *  getters below preserve the old `_activeContext` field's read semantics. */
  private _editContext: EditContext = { kind: 'top' }
  setEditContext(ctx: EditContext): void {
    if (editContextEq(ctx, this._editContext)) return
    this._editContext = ctx
    this.cancel()
  }

  /** The entered OBJECT id, or null. When set, Offset only acts on that
   *  object's faces (scoped editing) — unchanged from the old field. */
  /** The Viewport's context-path-aware face eligibility (same predicate the
   *  draw tools and Push/Pull take); `null` falls back to the default. */
  private _faceEligible: FaceEligible | null = null
  setFaceEligibility(pred: FaceEligible | null): void {
    this._faceEligible = pred
  }
  private _isEligible(object: bigint, instance: bigint | undefined): boolean {
    if (this._faceEligible !== null) return this._faceEligible(object, instance)
    return defaultFaceEligible(this.wasmScene, this._activeContext, object, instance)
  }

  private get _activeContext(): bigint | null {
    return this._editContext.kind === 'object' ? this._editContext.id : null
  }

  /**
   * The entered component INSTANCE id, or null. `pick_sketch_region` only
   * walks world-tree sketches, so Path B of `_pickTarget` calls
   * `pick_sketch_region_in_instance` instead whenever this is non-null —
   * exactly like `PushPullTool`'s Path B — and the sketch's context carries
   * the instance so the draft opens inside it.
   */
  private get _activeInstance(): bigint | null {
    return this._editContext.kind === 'instance' ? this._editContext.id : null
  }

  onPointerMove(snap: Snap | null, ray: Ray): void {
    this.lastSnap = snap
    if (this.stage.kind !== 'dragging') {
      this._updateHoverRefusal(ray)
      return
    }

    const distance = this._dragDistance(snap, ray)
    this.stage = {
      ...this.stage,
      distance,
      lastValidDistance: distance ?? this.stage.lastValidDistance,
    }
    if (distance === null) {
      // The cursor has no position on the target plane (ray past the plane's
      // horizon in a perspective view — ordinary mid-drag). Never leave a
      // stale loop or readout on screen: clear both, like CircleTool does,
      // and let the null stage.distance make a commit click a no-op.
      this._clearPreview()
      // A blocked region keeps its red outline and reason: a click is a
      // no-op for as long as the block holds, and the reason says why.
      this._drawBlocked()
      if (this.typed === '') this.onMeasurementCb('')
      return
    }
    this._drawPreview(distance)
    this._reportMeasurement(distance)
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    // Any pointer action ends the retype window — the next offset begins.
    this.disarmRetype()
    this._hoverRefusal = null
    if (this.stage.kind === 'idle') {
      this._pickTarget(ray)
      return
    }

    // Second click: commit at the click's own distance. A click while the
    // cursor is off the plane (no live distance) commits nothing — the drag
    // stays open until the cursor is back over the plane or Esc cancels.
    // A blocked region commits nothing: the red ghost and its reason stay.
    if (this.stage.blocked !== null) return
    // The click uses the typed value, so one it leaves in the box was refused.
    noteTypedAttempt()
    if (this._typedIsUnreadable()) {
      this._blockUnreadable()
      return
    }
    const fresh = this._dragDistance(snap, ray)
    // While a number is typed, the click commits it exactly like Enter, the
    // pointer only giving the side. A typed 0 is nothing typed.
    const typedMeters = this.typed === '' ? null : parseLengthToMeters(this.typed)
    if (typedMeters !== null && Math.abs(typedMeters) >= 1e-6) {
      if (fresh !== null) this.stage = { ...this.stage, distance: fresh, lastValidDistance: fresh }
      this._commitFromTyped(typedMeters)
      return
    }
    const final = fresh ?? this.stage.distance
    if (final === null) return
    // A distance that follows the cursor (not borrowed from a hard snap)
    // commits the DISPLAYED value through the typed path — sign rules
    // included — exactly as if typed. A hard-snap distance stays exact.
    const shown = displayedLength(Math.abs(final))
    if (fresh !== null && !(snap !== null && HARD_SNAP_KINDS.has(snap.kind)) && shown >= 1e-6) {
      this.stage = { ...this.stage, distance: fresh, lastValidDistance: fresh }
      this._commitFromTyped(shown)
      return
    }
    this._commit(final)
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
    // ── Ended window: typed keys show blocked (D39) ──
    this._checkRetype()
    if (this.stage.kind === 'idle' && this.retype.status() === 'ended' && this.retype.endedCaptures(ev.key)) {
      this._showEnded(this.retype.endedKey(ev.key))
      return
    }
    // Idle retype window (see `RetypeSpec`).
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
      return
    }

    if (this.stage.kind !== 'dragging') return

    if (ev.key === 'Enter') {
      if (this.stage.blocked !== null) return
      const meters = parseLengthToMeters(this.typed)
      if (meters !== null && Math.abs(meters) < 1e-6) this._blockZero()
      else if (meters !== null) this._commitFromTyped(meters)
      else if (this.typed !== '') {
        if (this._typedIsUnreadable()) this._blockUnreadable()
        this._refuse(this.typed)
      }
      return
    }
    if (isEntryKey(this.typed, ev.key, isLengthInputKey)) {
      this.typed = typeInto(this.typed, ev.key, (b, k) => editLengthBuffer(b, k, getLengthUnit()))
      this._typedEdited()
    }
  }

  cancel(): void {
    this.retype.close()
    this._clearZero()
    this._endedText = ''
    this.stage = { kind: 'idle' }
    this.typed = ''
    this._clearPreview()
    this.onMeasurementCb('')
    this.lastSnap = null
    this._hoverRefusal = null
  }

  // ── Stage 1: pick ──────────────────────────────────────────────────────────

  private _pickTarget(ray: Ray): void {
    const scene = this.wasmScene as unknown as PlaneUnitsScene
    // Path A: nearest object face (scoped to the editing context, like
    // Push/Pull — inside a context only the entered object is editable). The
    // face names the plane; the plane's listing names the region.
    const pick = this.wasmScene.pick_face(
      ray.origin[0], ray.origin[1], ray.origin[2],
      ray.direction[0], ray.direction[1], ray.direction[2],
    )
    if (pick !== undefined) {
      try {
        if (!this._regionInFront(ray, pick)) {
          this._pickFaceRegion(ray, pick)
          return
        }
      } finally {
        pick.free()
      }
    }

    // Path B: no object face, or a drawing in front of it — a free sketch's
    // region (top-level OR instance-context act — an instance context has its
    // own def-owned regions too). `pick_sketch_region` only walks world-tree
    // sketches, so an instance context calls the `_in_instance` sibling,
    // exactly like `PushPullTool`'s Path B. The sketch names the plane (the ground for a
    // ground sketch); the listing names the region.
    if (this._activeContext !== null) return
    const activeInstance = this._activeInstance
    const regionPick =
      activeInstance !== null
        ? this.wasmScene.pick_sketch_region_in_instance(
            activeInstance,
            ray.origin[0], ray.origin[1], ray.origin[2],
            ray.direction[0], ray.direction[1], ray.direction[2],
          )
        : this.wasmScene.pick_sketch_region(
            ray.origin[0], ray.origin[1], ray.origin[2],
            ray.direction[0], ray.direction[1], ray.direction[2],
          )
    if (regionPick === undefined) {
      // The region pick is interior-only, so a click landing ON the visible
      // boundary line — exactly where Offset invites clicking — always
      // missed. Fall back to the edge pick (which has the proper tolerance)
      // and resolve the edge to the region whose boundary carries it. World
      // sketches only: `pick_sketch_edge` has no `_in_instance` sibling.
      const viaEdge = this._pickRegionViaEdge(ray)
      if (viaEdge !== null) this._beginRegionDrag(viaEdge)
      return
    }
    try {
      const sketch = regionPick.sketch()
      const ctx = ctxOfSketchUnits(this.wasmScene, sketch, activeInstance)
      if (ctx === null) return // stale handle — stay idle
      const hit =
        regionOfFreeProfile(scene, ctx, sketch, regionPick.region()) ??
        regionUnderRay(scene, ctx, ray, 0)
      if (hit !== null) this._beginRegionDrag(hit)
    } finally {
      regionPick.free()
    }
  }

  /** Path A: start the drag on the region of the picked face's plane, or say
   *  why that face refuses. */
  private _pickFaceRegion(ray: Ray, pick: FacePick): void {
    const object = pick.object()
    const refusal = this._faceRefusal(object, pick.instance())
    if (refusal !== null) {
      this.onToast(refusal.message, refusal.code)
      return
    }
    if (this._activeContext !== null && object !== this._activeContext) return
    const ctx = ctxOfFace(this.wasmScene, object, pick.face(), null)
    if (ctx === null) return
    const hit = regionUnderRay(this.wasmScene as unknown as PlaneUnitsScene, ctx, ray, EDGE_PICK_FRACTION * Math.max(pick.depth(), 0))
    if (hit !== null) this._beginRegionDrag(hit)
  }

  /** Resolve a click that landed on a free sketch EDGE to the region whose
   *  boundary carries it. Null when nothing usable is under the cursor
   *  (open-line edge, stale handles, no sketch at all). */
  private _pickRegionViaEdge(ray: Ray): PickedRegion | null {
    const edgePick = this.wasmScene.pick_sketch_edge(
      ray.origin[0], ray.origin[1], ray.origin[2],
      ray.direction[0], ray.direction[1], ray.direction[2],
      sketchPickRadius(),
    )
    if (edgePick === undefined) return null
    try {
      const sketch = edgePick.sketch()
      const ends = this.wasmScene.sketch_edge_endpoints(sketch, edgePick.edge())
      if (ends === undefined || ends.length < 6) return null
      const ctx = ctxOfSketchUnits(this.wasmScene, sketch, null)
      if (ctx === null) return null
      return regionOfSegment(
        this.wasmScene as unknown as PlaneUnitsScene,
        ctx,
        [ends[0], ends[1], ends[2]],
        [ends[3], ends[4], ends[5]],
      )
    } finally {
      edgePick.free()
    }
  }

  /** Start the drag on a picked region: the drag plane is the region's own
   *  plane (the context's), anchored at its first outer vertex. */
  private _beginRegionDrag(hit: PickedRegion): void {
    const { outer } = hit.region
    if (outer.length < 3) return
    const boundary = new Float32Array(outer.length * 3)
    outer.forEach((p, i) => boundary.set(p, i * 3))
    this._beginDrag(
      { ctx: hit.ctx, regionKey: hit.region.key, onFace: hit.region.over !== null },
      boundary,
      hit,
      hit.point,
      hit.normal,
    )
  }

  private _beginDrag(
    target: OffsetTarget,
    boundary: Float32Array,
    region: PickedRegion,
    planePoint: V3,
    planeNormal: V3,
  ): void {
    this.typed = ''
    this._clearZero()
    this.stage = {
      kind: 'dragging',
      target,
      boundary,
      region,
      planePoint,
      planeNormal,
      distance: null,
      lastValidDistance: null,
      blocked: this._blockedReasonFor(region),
    }
    // The probe already ran: show the red outline and the reason at the pick,
    // so a click or Enter before any pointer move is not unexplained.
    this._drawBlocked()
  }

  /** A document was loaded in place: a drag's region belongs to the old one. */
  onDocumentReset(): void {
    this.cancel()
  }

  /** Undo/redo changes what the picked region is: the probe and the rings
   *  are a snapshot from the pick, so an open drag ends (a fresh pick
   *  re-probes the real state) rather than keep a stuck red or a stale
   *  pass-through. */
  onHistoryChanged(): void {
    if (this.stage.kind === 'dragging') this.cancel()
  }

  /** The kernel refuses a region whose rings touch at a point
   *  (`RegionTouchesHole`) at every distance and sign, and its preview
   *  throws exactly that. Read it once at the pick; any other error (a
   *  stale handle, a collapse) is not a block. The kernel does not say
   *  which rings touch, so the rings do: a hole sharing a vertex with the
   *  outer ring is the outer-edge case, otherwise holes sharing a vertex. */
  private _blockedReasonFor(hit: PickedRegion): string | null {
    try {
      this.wasmScene.offset_region_preview(hit.ctx, keyToId(hit.region.key), PROBE_DISTANCE)
      return null
    } catch (err) {
      if (parseKernelErrorCode(err) !== 'RegionTouchesHole') return null
    }
    const { outer, holes } = hit.region
    const vkey = (p: V3): string => `${p[0].toFixed(6)},${p[1].toFixed(6)},${p[2].toFixed(6)}`
    const outerKeys = new Set(outer.map(vkey))
    if (holes.some((h) => h.some((p) => outerKeys.has(vkey(p))))) {
      return t`Offset can’t be used on a face where a hole touches the outer edge at a point. Move the hole away first.`
    }
    return t`Offset can’t be used on a face where two holes touch at a point. Move one hole away first.`
  }

  // ── Stage 2: drag ──────────────────────────────────────────────────────────

  /** The signed offset distance for the current cursor: the in-plane
   * distance from the target boundary, negative inside it. A deliberate
   * inference snap contributes its exact point (projected to the plane), so
   * the offset distance can lock onto real geometry; free drags follow the
   * ray-plane intersection. */
  private _dragDistance(snap: Snap | null, ray: Ray): number | null {
    if (this.stage.kind !== 'dragging') return null
    const { boundary, planePoint, planeNormal } = this.stage

    let p: V3 | null = null
    if (snap !== null && HARD_SNAP_KINDS.has(snap.kind)) {
      // Project the snapped point onto the target plane.
      const d =
        (snap.x - planePoint[0]) * planeNormal[0] +
        (snap.y - planePoint[1]) * planeNormal[1] +
        (snap.z - planePoint[2]) * planeNormal[2]
      p = [
        snap.x - planeNormal[0] * d,
        snap.y - planeNormal[1] * d,
        snap.z - planeNormal[2] * d,
      ]
    } else {
      p = rayPlaneIntersect(ray.origin, ray.direction, planePoint, planeNormal)
    }
    if (p === null) return null
    return signedOffsetDistance(p, boundary, planeNormal)
  }

  // ── Preview ────────────────────────────────────────────────────────────────

  private _drawPreview(distance: number): void {
    this._clearPreview()
    if (this.stage.kind !== 'dragging') return
    const { region } = this.stage

    // A blocked region has no offset to show, at any distance.
    if (this.stage.blocked !== null) {
      this._drawBlocked()
      return
    }
    if (Math.abs(distance) < 1e-6) return

    // The ghost is the kernel's own offset of the region (exact: arcs keep
    // their circle); an impossible distance (collapse, spiked corner) draws
    // nothing — the vanished preview IS the feedback, and a commit would
    // surface the kernel's typed error.
    let loops: number[][]
    try {
      loops = decodeOffsetLoops(
        this.wasmScene.offset_region_preview(region.ctx, keyToId(region.region.key), distance),
      )
    } catch {
      return
    }

    // The ghost takes the SOURCE's color: a region over a face is part of
    // that solid (orange), a free region belongs to no solid (blue).
    const attached = region.region.over !== null && region.region.extrude === null
    const style = {
      ...PREVIEW_LINE_STYLE,
      color: attached
        ? readPreviewTint(PREVIEW_DRAW_JOINED_TOKEN, PREVIEW_DRAW_JOINED_FALLBACK)
        : readPreviewTint(PREVIEW_DETACHED_TOKEN, PREVIEW_DETACHED_FALLBACK),
    }
    for (const loop of loops) {
      if (loop.length < 9) continue
      // The offset loops are the geometry the commit draws, so inside a
      // component session every other copy shows them too (markSessionGhost).
      this.preview.add(markSessionGhost(makeFatSegments(loopToSegmentPairs(loop), style)))
    }
  }

  /** A blocked region's own outline in the blocked color, Push/Pull's red
   *  cue, with the reason on the status line. No-op when not blocked. */
  private _drawBlocked(): void {
    if (this.stage.kind !== 'dragging' || this.stage.blocked === null) return
    const { region } = this.stage
    const style = { ...PREVIEW_LINE_STYLE, color: cueColors().blocked }
    for (const ring of [region.region.outer, ...region.region.holes]) {
      if (ring.length < 3) continue
      const flat: number[] = []
      for (const p of ring) flat.push(p[0], p[1], p[2])
      this.preview.add(markSessionGhost(makeFatSegments(loopToSegmentPairs(flat), style)))
    }
    this._redReason = this.stage.blocked
  }

  private _clearPreview(): void {
    this._redReason = null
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

  // ── Commit ─────────────────────────────────────────────────────────────────

  /** Commit from the typed VCB buffer: magnitude from the typed length. A
   * typed minus is inward, as the readout shows it; otherwise the sign comes
   * from the drag direction — the live one, or the last valid one when
   * the cursor happens to be off the plane at Enter (an excursion must not
   * discard the side the user already established). With no drag direction
   * at all (no movement yet), a face offset defaults inward (the only
   * direction that can land on the face) and a region offset defaults
   * outward. */
  private _commitFromTyped(meters: number): void {
    if (this.stage.kind !== 'dragging') return
    const { target, distance, lastValidDistance } = this.stage
    const directional = distance ?? lastValidDistance
    const sign =
      meters < 0 || (directional !== null && directional < 0)
        ? -1
        : directional !== null && directional > 0
          ? 1
          : target.onFace
            ? -1
            : 1
    this._commit(Math.abs(meters) * sign)
  }

  private _commit(distance: number): void {
    if (this.stage.kind !== 'dragging') return
    const { target } = this.stage

    if (Math.abs(distance) < 1e-6) {
      this.onToast(t`Move more before committing the offset`)
      return
    }

    this.stage = { kind: 'idle' }
    this.typed = ''
    this._clearZero()
    this._clearPreview()
    this.onMeasurementCb('')

    const genBefore = this.wasmScene.history_generation()
    // The commit refreshes the document: that is not another write (D36).
    this.retype.ownWrite(() => {
      if (this._commitTarget(target, distance)) {
        this.retype.armFrom({ target, distance }, genBefore)
      }
    })
  }

  /**
   * Redo the offset just committed at |`d`| — the committed direction for a
   * positive value, the opposite for a negative one — through the shared
   * window (undo the commit, re-commit, roll back on refusal).
   */
  private _retypeDistance(d: number, typedText: string): void {
    const spec = this.retype.spec
    if (spec === null) return
    // A zero never gets here: Enter blocks it first (D43).
    if (Math.abs(d) < 1e-6) return
    const signed = (spec.distance < 0 ? -1 : 1) * d
    const outcome = this.retype.apply(
      (hot) => this._commitTarget(hot.target, signed),
      (hot) => this._commitTarget(hot.target, hot.distance),
      (hot) => ({ ...hot, distance: signed }),
    )
    if (outcome === 'stale') {
      // Found too late: the window is over and the text goes back (D41).
      let shown: string | null = null
      for (const ch of typedText) shown = this.retype.endedKey(ch)
      this._showEnded(shown)
    }
  }

  /** The kernel commit for `target` at `distance` — ONE draft on the
   *  region's context. True when accepted (false = refused, toasted). */
  private _commitTarget(target: OffsetTarget, distance: number): boolean {
    try {
      const { report } = runDraft(this.wasmScene, { kind: 'ctx', ctx: target.ctx }, t({ context: 'tool', message: 'Offset' }), (d) => {
        this.wasmScene.draft_offset_region(d, keyToId(target.regionKey), distance)
      })
      refreshAfterDraft(report, {
        onToast: (m) => this.onToast(m),
        onObject: (o) => this.onFaceImprint(o),
        onSketch: () => this.onCommit(target),
      })
      return true
    } catch (err) {
      const code = parseKernelErrorCode(err)
      const rawMsg = err instanceof Error ? err.message : String(err)
      const message = kernelErrorMessage(code ?? 'Unknown', rawMsg)
      this.onToast(message, code ?? undefined)
      return false
    }
  }


  /** Live measurement: the typed buffer once the user starts typing,
   * otherwise the signed live distance (inward reads negative). */
  private _reportMeasurement(distance: number): void {
    if (this.typed !== '') {
      this._emitTyped()
      return
    }
    this.onMeasurementCb(formatLength(distance))
  }
}
