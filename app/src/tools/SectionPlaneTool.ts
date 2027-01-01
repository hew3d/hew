/**
 * SectionPlaneTool — Tools ▸ Section Plane: a NON-DESTRUCTIVE clipping plane
 * for looking inside a model (wall thickness, clearance, voids). Distinct
 * from `SliceTool`, which destructively splits a solid into two Objects —
 * Section never touches the document; it only drives the render-time clip
 * owned by `sectionManager.ts`/`SceneRenderer`. DESIGN §1/§5 hold the full
 * behavioral contract this implements.
 *
 * Three gestures, all through the plain `Tool` interface (`onPointerMove` /
 * `onPointerDown` / `onKey` — there is no pointer-up in this interface, so
 * every gesture here is click-move-click, the same idiom `PushPullTool` and
 * `SliceTool` already use):
 *
 *   1. **Place** (idle stage, click NOT on the current widget): resolves a
 *      plane from the hovered face (`face_plane`, coincident with + normal
 *      to it) or, off any face, an axis-aligned horizontal plane at the
 *      ground (Z=0, DESIGN §1) under the cursor. Always REPLACES the
 *      current section (one at a time — DESIGN §1) via `onPlace`. The tool
 *      STAYS ACTIVE after placing (it does NOT spring back to Select) so the
 *      user can immediately sweep, toggle, or delete the section — the
 *      natural inspect-tool flow, and what lets Delete target the section
 *      rather than the document selection (a spring-back to Select would
 *      leave Delete deleting the selected object, since the App-level Delete
 *      guard keys off THIS tool being active). A deliberate deviation from
 *      DESIGN §1's "springs back to Select", driven by the review's
 *      Delete-must-not-destroy-the-object check.
 *   2. **Offset-sweep the widget** (idle stage, click ON the current
 *      widget's rectangle — `_hitWidget`): arms an `offsetting` stage.
 *      Every further pointer move projects the ray onto the plane's own
 *      normal axis (`projectRayOntoAxis`, the same closest-point-on-a-line
 *      math `PushPullTool` uses for its extrude drag) to get a live delta
 *      from the grab point, previewed via `onOffsetPreview` (cheap,
 *      renderer-side, no material rebuild — see `SceneRenderer.
 *      updateSectionPlaneOffset`). Seen straight along the normal the
 *      pointer cannot move the plane: the offset holds, and a typed
 *      distance slides it. The gesture resolves on the SECOND
 *      click or Enter (typed exact offset, reusing the VCB machinery). A
 *      SECOND click that still lands on the (moved) widget commits the sweep
 *      past `OFFSET_DRAG_THRESHOLD_M` (`onOffsetCommit`) or, within
 *      threshold, toggles active (`onToggle`); a second click that MISSES
 *      the widget abandons the arm and re-places on whatever it hit instead
 *      (so "click widget, then click a face" re-places rather than jumping
 *      the offset). This tool does NOT spring back to Select after a
 *      sweep/toggle — sweeping is "the primary inspection gesture" (DESIGN
 *      §1), meant to be repeated.
 *
 *      Note the click-move-click reality: a single physical tap on the
 *      widget only ARMS the stage; it does not resolve on its own (the
 *      `Tool` interface has no pointer-up). The dependable one-action toggle
 *      is therefore the **View ▸ Section Cut** command
 *      (`toggleSectionActive`, same `toggle-section-active` action id it
 *      always had — moved out of Tools in section-plane-polish), which every
 *      doc/status-hint points users to rather than promising a single-click
 *      toggle this gesture can't deliver; the within-threshold toggle path
 *      here is a convenience for the "grab, decide not to move, release"
 *      case.
 *   3. **Delete** (idle stage, Delete/Backspace, a section exists): removes
 *      the section via `onDelete` — "the model returns to whole." The tool
 *      captures Delete/Backspace (via `capturesKey`) ONLY while a section
 *      exists, so the App-level Delete handler backs off and never ALSO
 *      deletes the document selection. Esc during an offset-drag reverts to
 *      the committed plane instead (`onCancelOffset`) rather than deleting.
 *
 * The section entity is deliberately NOT folded into the app's generic
 * NodeRef/Outliner selection system (DESIGN §8 scopes out an Outliner entry
 * and full Move-tool integration for v0.3.0) — this tool owns its own
 * pick/drag/delete lifecycle end to end, self-contained, the same way
 * `SceneRenderer`'s construction-guide picking (`pickGuide` in Viewport.tsx)
 * is a bespoke, lighter-weight sibling of full node selection rather than a
 * NodeRef itself.
 */

import { t } from '@lingui/core/macro'
import * as THREE from 'three'
import type { Tool, Snap, OnMeasurement } from './types'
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
import { facePlaneBasis, projectRayOntoAxis, rayPlaneIntersect, type V3 } from '../viewport/geoHelpers'
import { createSectionPlane, offsetSectionPlane, type SectionPlane } from '../viewport/sectionManager'
import type { SectionWidgetCoverage } from '../viewport/SceneRenderer'
import { editLengthBuffer, isLengthInputKey } from './moveInput'
import { isEntryKey, noteTypedAttempt, openEntryClass, typedEntryBlocked, typeInto, type EntryClass, typedLengthReadout } from './typedEntry'
import { formatLength, parseTypedLength, getLengthUnit } from '../settings/units'

export type OnSectionPlace = (origin: V3, normal: V3) => void
export type OnSectionOffsetPreview = (plane: SectionPlane) => void
export type OnSectionOffsetCommit = (plane: SectionPlane) => void
export type OnSectionToggle = () => void
export type OnSectionDelete = () => void
export type OnSectionCancelOffset = () => void
export type GetCurrentSectionPlane = () => SectionPlane | null
export type OnToast = (message: string, code?: string) => void

/** Net world-space movement (meters) along the plane's normal that turns a
 * press-on-the-widget into a genuine sweep rather than a plain click
 * (toggle) — the world-space counterpart of `dragMove.ts`'s pixel
 * `DRAG_MOVE_THRESHOLD_PX` (that threshold is unavailable here: the `Tool`
 * interface hands gestures a `Ray`, not screen pixels — see the module doc).
 * 1 mm comfortably exceeds float/ray noise on a static click while staying
 * far below any deliberate sweep. */
export const OFFSET_DRAG_THRESHOLD_M = 0.001

/** Preview/placement color — matches `SceneRenderer`'s committed widget
 * color (kept as a literal in both places rather than a cross-module import;
 * see that file's `SECTION_WIDGET_COLOR`). Distinct from Slice's purple
 * preview so the two tools never look like the same feature. */
const PREVIEW_COLOR = 0x00bcd4
/** Placement-hover fill opacity. Brought down from 0.22 alongside D2's
 * edges-first pass on the COMMITTED widget (SceneRenderer's
 * SECTION_WIDGET_FILL_OPACITY_ACTIVE dropped to 0.05) — left noticeably
 * more opaque than the committed widget on purpose: this is a live,
 * actively-watched placement cue the user is deciding against, not a
 * settled fixture that should recede once placed. */
const PREVIEW_FILL_OPACITY = 0.12
/**
 * Screen-constant scale for the PLACEMENT preview quad (not the committed
 * widget, which SceneRenderer sizes to the real scene bounds), fed to
 * `screenConstantWorldHalf` (`viewport/math.ts`) every frame in
 * `updateDiskScale` — replaces a former `worldHalf = PREVIEW_SCREEN_K *
 * cameraDistance` constant (K = 0.06) that baked `tan(fov/2)/viewportHeight`
 * into a single number and so drifted whenever the fov changed or the
 * viewport was resized. `legacyScreenConstantToPixels` converts that old K,
 * evaluated at the app's reference fov/viewport, into an equivalent pixel
 * size — unchanged from before at that baseline (mirrors SliceTool's
 * PLANE_SCREEN_PX, same source K) and now ACTUALLY constant everywhere else
 * too.
 */
const PREVIEW_SCREEN_PX = legacyScreenConstantToPixels(0.06, LEGACY_REFERENCE_FOV_DEG, LEGACY_REFERENCE_VIEWPORT_HEIGHT_PX)
const PREVIEW_BASE_HALF = 1

/** Whether two section planes cut in the same place, active or not. */
function sameCut(a: SectionPlane, b: SectionPlane): boolean {
  const same = (p: V3, q: V3) => Math.hypot(p[0] - q[0], p[1] - q[1], p[2] - q[2]) <= 1e-9
  return same(a.origin, b.origin) && same(a.normal, b.normal)
}

function normalizeOrZ(v: V3): V3 {
  const len = Math.hypot(v[0], v[1], v[2])
  return len < 1e-9 ? [0, 0, 1] : [v[0] / len, v[1] / len, v[2] / len]
}

/** Whether `ray` looks along the unit `normal`, within about 0.08 degrees. */
function isEndOn(ray: Ray, normal: V3): boolean {
  const d = normalizeOrZ(ray.direction)
  return Math.abs(d[0] * normal[0] + d[1] * normal[1] + d[2] * normal[2]) > 1 - 1e-6
}

type Stage =
  | { kind: 'idle' }
  | {
      kind: 'offsetting'
      /** The plane as it was when the widget was grabbed — Esc reverts to
       * exactly this, and every live delta is measured from it. */
      basePlane: SectionPlane
      /** Axis-projected distance of the GRAB point itself (not necessarily
       * 0 — the click may land anywhere on the widget), so `delta` below is
       * relative to where the user actually grabbed it. */
      baseDistance: number
      /** Latest net signed offset from the grab point, meters. */
      delta: number
      /** `baseDistance` or the last pointer position no longer says where
       * `delta` sits: the grab was seen straight on, or the view turned
       * while the sweep was. The next angled ray re-anchors it. */
      reanchor: boolean
    }

export class SectionPlaneTool implements Tool {
  readonly name = 'Section Plane'

  /** Live status-bar guidance (see Tool.statusHint). */
  statusHint(): string {
    if (this.stage.kind === 'offsetting') {
      // Seen straight along its normal the plane cannot follow the pointer.
      if (this.sweepEndOn) return t`Type a distance to slide the cut, then press Enter. From this view the pointer can't move it. Esc reverts.`
      return t`Move to sweep the cut, click to set it — or type an exact distance. Esc reverts.`
    }
    return this.getCurrentPlane() !== null
      ? t`Click the widget then move to sweep the cut; click a face to re-place. Delete removes it; toggle it off from View ▸ Section Cut.`
      : t`Click a face to section it there, or click the ground for a horizontal cut.`
  }

  /** Last snap seen on hover (idle stage only — offsetting has its own
   * axis-projected math and does not consult snap). */
  lastSnap: Snap | null = null

  private stage: Stage = { kind: 'idle' }
  /** Whether the last ray of a live sweep ran along the plane's normal. */
  private sweepEndOn = false
  private preview: THREE.Group
  private previewPlane: THREE.Group | null = null
  private wasmScene: WasmScene
  private getCurrentPlane: GetCurrentSectionPlane
  /** Live accessor for the CURRENT widget's coverage rectangle (half-extents
   * + center offset in the plane's own u,v basis) — used only for
   * `_hitWidget`'s bounds check. Reads `SceneRenderer.
   * currentSectionWidgetCoverage()`, a cached field (no scene-graph walk),
   * so unlike a construction-time snapshot this stays correct across a
   * widget resize (a model edit growing/shrinking it, D1) without this tool
   * needing to know that happened. */
  private getWidgetCoverage: () => SectionWidgetCoverage | null
  private onPlace: OnSectionPlace
  private onOffsetPreview: OnSectionOffsetPreview
  private onOffsetCommit: OnSectionOffsetCommit
  private onToggle: OnSectionToggle
  private onDelete: OnSectionDelete
  private onCancelOffset: OnSectionCancelOffset
  private onToast: OnToast
  private onMeasurementCb: OnMeasurement

  /** VCB buffer — raw string being typed by the user (offset along the normal). */
  private typed: string = ''

  /** The plane an offset was last committed from, kept so a typed distance
   *  can re-apply a corrected offset right after the commit, until the next
   *  click, Escape or tool switch (a digit never falls through to the tool
   *  shortcuts). Retyping commits again from this original plane and
   *  overwrites the earlier offset: section commits are view state, not
   *  kernel history, so there is nothing to undo first (Undo ends this
   *  window, via `forgetRecall`). */
  private _recallBase: SectionPlane | null = null
  /** The plane the document held right after that commit. */
  private _recallSeen: SectionPlane | null = null

  constructor(
    wasmScene: WasmScene,
    previewGroup: THREE.Group,
    getCurrentPlane: GetCurrentSectionPlane,
    getWidgetCoverage: () => SectionWidgetCoverage | null,
    onPlace: OnSectionPlace,
    onOffsetPreview: OnSectionOffsetPreview,
    onOffsetCommit: OnSectionOffsetCommit,
    onToggle: OnSectionToggle,
    onDelete: OnSectionDelete,
    onCancelOffset: OnSectionCancelOffset,
    onToast: OnToast,
    onMeasurement: OnMeasurement = () => { /* no-op */ },
  ) {
    this.wasmScene = wasmScene
    this.preview = previewGroup
    this.getCurrentPlane = getCurrentPlane
    this.getWidgetCoverage = getWidgetCoverage
    this.onPlace = onPlace
    this.onOffsetPreview = onOffsetPreview
    this.onOffsetCommit = onOffsetCommit
    this.onToggle = onToggle
    this.onDelete = onDelete
    this.onCancelOffset = onCancelOffset
    this.onToast = onToast
    this.onMeasurementCb = onMeasurement
  }

  // ── Optional Tool interface extensions ─────────────────────────────────

  /** True while the offset-drag's typed VCB is live — the coarse verdict for
   * callers that don't pass a key. Per-key routing goes through `capturesKey`
   * below (the App-level Delete handler and the Viewport's keydown routing
   * both prefer it when present). */
  capturingInput(): boolean {
    return this.stage.kind === 'offsetting'
  }

  /**
   * Per-key refinement of `capturingInput` (see Tool.capturesKey). Two cases:
   *
   *  - **Offsetting**: capture the whole keyboard, like MoveTool's live
   *    two-click stage — the length VCB legitimately eats letters (unit
   *    suffixes) and Space ("5' 3"), and no bare keystroke should leak out
   *    mid-drag.
   *  - **Idle**: capture Delete/Backspace ONLY when a section actually exists
   *    to remove. This is the fix for the destructive double-delete: the
   *    App-level Delete/Backspace handler backs off exactly when this returns
   *    true, so with a section placed, Delete removes ONLY the section and
   *    never also runs a real kernel delete of the document selection. With
   *    NO section placed, Delete falls through to its normal meaning (delete
   *    the selection) — this tool has nothing of its own to delete.
   *
   * Everything else (tool-switch letters, etc.) falls through to its global
   * meaning while idle.
   */
  capturesKey(key: string): boolean {
    if (this.stage.kind === 'offsetting') return true
    if (this._ownsRetypeKey(key)) return true
    if (key === 'Delete' || key === 'Backspace') return this.getCurrentPlane() !== null
    return false
  }

  /** Whether `key` belongs to the post-commit retype buffer. With an empty
   *  buffer only a digit, '.' or a leading '-' opens it; Backspace and
   *  Delete stay free to delete the section. */
  private _ownsRetypeKey(key: string): boolean {
    if (this._recallBase === null) return false
    if (this.typed !== '') return key === 'Enter' || key === 'Backspace' || isLengthInputKey(key)
    return /^[0-9.,-]$/.test(key)
  }

  /** Escape belongs to the tool while a drag is live or a retype buffer is open. */
  hasArmedGesture(): boolean {
    return this.capturingInput() || this.typed !== ''
  }

  /** Drop the post-commit retype window (and any half-typed distance).
   *  Called by the Viewport on undo, redo and delete, so a retype never
   *  re-applies an offset to a plane the document no longer has. Leaves a
   *  live offset drag alone. */
  forgetRecall(): void {
    if (this.stage.kind !== 'idle') return
    if (this._recallBase === null && this.typed === '') return
    this._recallBase = null
    this.typed = ''
    this.onMeasurementCb('')
  }

  /** Same hook under the name the Viewport's post-commit sweep also calls. */
  disarmRetype(): void {
    this.forgetRecall()
  }

  /** A new or loaded document replaced the Scene: rewind completely. */
  onDocumentReset(): void {
    this.cancel()
  }

  // ── Tool interface ──────────────────────────────────────────────────────

  /** A Scene or View > Section Cut can change the plane under a live sweep.
   *  A different plane ends the sweep; a Cut toggle is carried into it. */
  private _settleSweep(): void {
    if (this.stage.kind !== 'offsetting') return
    const { basePlane } = this.stage
    const current = this.getCurrentPlane()
    if (current !== null && sameCut(current, basePlane)) {
      if (current.active !== basePlane.active) {
        this.stage = { ...this.stage, basePlane: { ...basePlane, active: current.active } }
      }
      return
    }
    this.stage = { kind: 'idle' }
    this.typed = ''
    this.onMeasurementCb('')
    this.onCancelOffset()
  }

  onPointerMove(snap: Snap | null, ray: Ray): void {
    this._settleSweep()
    if (this.stage.kind === 'offsetting') {
      const { basePlane } = this.stage
      const delta = this._followPointer(ray)
      this.onOffsetPreview(offsetSectionPlane(basePlane, delta))
      this._reportOffset(delta)
      return
    }

    this.lastSnap = snap
    if (snap === null || this._hitWidget(ray) !== null) {
      // Hovering the widget (or off the model entirely) previews nothing —
      // a widget hover is the more specific gesture (§ module doc point 2).
      this._clearPreview()
      return
    }
    this._buildPreviewPlane(this._resolveOrigin(snap), this._resolveNormal(snap))
  }

  onPointerDown(snap: Snap | null, ray: Ray): void {
    this._settleSweep()
    if (this.stage.kind !== 'offsetting' && this._recallBase !== null) {
      this._recallBase = null
      this.typed = ''
      this.onMeasurementCb('')
    }
    if (this.stage.kind === 'offsetting') {
      // The second click resolves the drag ONLY when it still lands on the
      // widget (the widget slid to `basePlane` offset by the current delta,
      // so test THAT previewed rectangle, not the committed one). A click
      // that misses the widget — e.g. on a distant face to re-place — must
      // not produce a surprise offset jump: abandon the arm (reverting the
      // live preview) and fall through to a fresh placement below.
      const { basePlane, delta } = this.stage
      if (this._rayHitsWidgetPlane(ray, offsetSectionPlane(basePlane, delta))) {
        this._commitOffsetOrToggle(ray)
        return
      }
      this.stage = { kind: 'idle' }
      this.typed = ''
      this.onMeasurementCb('')
      this.onCancelOffset()
      // fall through to placement
    }

    const hit = this._hitWidget(ray)
    if (hit !== null) {
      this.typed = ''
      this.sweepEndOn = isEndOn(ray, hit.plane.normal)
      this.stage = { kind: 'offsetting', basePlane: hit.plane, baseDistance: hit.distanceAlongNormal, delta: 0, reanchor: this.sweepEndOn }
      this._clearPreview()
      return
    }

    if (snap === null) return
    const origin = this._resolveOrigin(snap)
    const normal = this._resolveNormal(snap)
    this._clearPreview()
    this.onPlace(origin, normal)
  }

  /** The camera moved. A sweep seen straight on holds its offset, so the
   *  pointer is measured afresh once the view is angled again. */
  onViewChanged(): void {
    if (this.stage.kind === 'offsetting' && this.sweepEndOn) this.stage = { ...this.stage, reanchor: true }
  }

  /** The offset a live sweep has with the pointer on `ray`. Seen straight
   *  along its normal the plane cannot follow the pointer, so it holds. */
  private _followPointer(ray: Ray): number {
    if (this.stage.kind !== 'offsetting') return 0
    const { basePlane, baseDistance, delta, reanchor } = this.stage
    this.sweepEndOn = isEndOn(ray, basePlane.normal)
    if (this.sweepEndOn) return delta
    const cursorDistance = projectRayOntoAxis(ray.origin, ray.direction, basePlane.origin, basePlane.normal)
    if (reanchor) {
      this.stage = { ...this.stage, baseDistance: cursorDistance - delta, reanchor: false }
      return delta
    }
    this.stage = { ...this.stage, delta: cursorDistance - baseDistance }
    return cursorDistance - baseDistance
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      this.cancel()
      return
    }

    this._settleSweep()
    if (this.stage.kind === 'idle') {
      if (this._ownsRetypeKey(ev.key)) {
        if (ev.key === 'Enter') {
          const meters = parseTypedLength(this.typed)
          if (meters !== null) {
            const base = this._recallBase
            this.typed = ''
            this.onMeasurementCb('')
            // The document's plane changed under the window (scene activation
            // or Section Cut): do not re-apply a stale base.
            const cur = this.getCurrentPlane()
            const seen = this._recallSeen
            if (base === null || cur === null || seen === null || !sameCut(cur, seen) || cur.active !== seen.active) {
              this._recallBase = null
              return
            }
            this._commitFrom(base, meters)
          } else if (this.typed !== '') {
            noteTypedAttempt()
            this.showTypedEntry()
          }
        } else if (isEntryKey(this.typed, ev.key, isLengthInputKey)) {
          this.typed = typeInto(this.typed, ev.key, (b, k) => editLengthBuffer(b, k, getLengthUnit()))
          this.showTypedEntry()
        }
        return
      }
      if ((ev.key === 'Delete' || ev.key === 'Backspace') && this.getCurrentPlane() !== null) {
        this.forgetRecall()
        this.onDelete()
      }
      return
    }

    // 'offsetting' — numeric VCB, same grammar as PushPull/Slice/Move.
    if (ev.key === 'Enter') {
      const meters = parseTypedLength(this.typed)
      if (meters !== null) this._commitOffsetFromTyped(meters)
      else if (this.typed !== '') {
        noteTypedAttempt()
        this.showTypedEntry()
      }
      return
    }
    if (isEntryKey(this.typed, ev.key, isLengthInputKey)) {
      this.typed = typeInto(this.typed, ev.key, (b, k) => editLengthBuffer(b, k, getLengthUnit()))
      this.showTypedEntry()
    }
  }

  /** The typed-buffer readout, suffixed for metric formats. */
  private _typedReadout(): string {
    return typedLengthReadout(this.typed)
  }

  typedEntryClass(): EntryClass | null {
    return openEntryClass(this.typed, 'length')
  }

  /** Report the typed buffer, red when it cannot be read (ruling 6). */
  showTypedEntry(): void {
    const blocked = typedEntryBlocked(this.typed, 'length')
    if (blocked !== undefined) this.onMeasurementCb(this._typedReadout(), { blocked })
    else this.onMeasurementCb(this._typedReadout())
  }

  cancel(): void {
    // A cancel mid-drag (Esc, or the Viewport switching tools out from under
    // an in-progress sweep) must revert the LIVE preview back to the
    // committed plane — otherwise the widget is left rendered at an
    // uncommitted offset while sectionManager still holds the old one.
    if (this.stage.kind === 'offsetting') {
      this.onCancelOffset()
    }
    this.stage = { kind: 'idle' }
    this.typed = ''
    this._recallBase = null
    this._clearPreview()
    this.lastSnap = null
    this.onMeasurementCb('')
  }

  // ── Private helpers ─────────────────────────────────────────────────────

  private _reportOffset(delta: number): void {
    if (this.typed !== '') {
      this.showTypedEntry()
      return
    }
    this.onMeasurementCb(formatLength(delta))
  }

  private _commitOffsetFromTyped(delta: number): void {
    if (this.stage.kind !== 'offsetting') return
    const { basePlane } = this.stage
    this.stage = { kind: 'idle' }
    this.typed = ''
    this.onMeasurementCb('')
    this._commitFrom(basePlane, delta)
  }

  /** Commit `base` moved by `delta`, leaving the retype window open on it. */
  private _commitFrom(base: SectionPlane, delta: number): void {
    this._recallBase = base
    this.onOffsetCommit(offsetSectionPlane(base, delta))
    const now = this.getCurrentPlane()
    this._recallSeen = now === null ? null : { origin: [...now.origin], normal: [...now.normal], active: now.active }
  }

  /**
   * Resolve the SECOND click of the offset-drag. Seen straight on, the
   * pointer says nothing about depth: a typed distance commits as Enter
   * would, and with none typed the held offset stands. Otherwise recomputes
   * the delta fresh from THIS click's own ray (mirroring
   * `PushPullTool._commit`'s re-derive at commit) rather than trusting the last hover move's stored value, so a
   * click that lands a frame after the last move still reflects exactly
   * where the pointer went down. Past the world-space threshold it's a
   * genuine sweep; under it, it's a plain click on the widget — toggle
   * active (DESIGN §1's "clicking the widget toggle[s] the section").
   */
  private _commitOffsetOrToggle(ray: Ray): void {
    if (this.stage.kind !== 'offsetting') return
    const { basePlane } = this.stage
    const delta = this._followPointer(ray)
    if (this.sweepEndOn && this.typed !== '') {
      // The click would use the typed distance: an unreadable one stays, red.
      noteTypedAttempt()
      if (typedEntryBlocked(this.typed, 'length') !== undefined) {
        this.showTypedEntry()
        return
      }
      const meters = parseTypedLength(this.typed)
      // What does not read is refused and the sweep stays, as on Enter.
      if (meters !== null) this._commitOffsetFromTyped(meters)
      else {
        noteTypedAttempt()
        this.showTypedEntry()
      }
      return
    }
    this.stage = { kind: 'idle' }
    this.typed = ''
    this.onMeasurementCb('')
    if (Math.abs(delta) < OFFSET_DRAG_THRESHOLD_M) {
      this.onToggle()
      return
    }
    this._commitFrom(basePlane, delta)
  }

  /**
   * Whether `ray` hits the rectangle of `plane`'s widget: a ray/plane
   * intersection followed by an in-plane bounds check against the CURRENT
   * coverage rectangle (`getWidgetCoverage()` — the same shape
   * `SceneRenderer` actually sizes the rendered rectangle to, read live so
   * a widget resize is never out of sync with what's clickable). False when
   * the ray is parallel to the plane, no widget is currently rendered, or
   * the hit falls outside the rectangle.
   */
  private _rayHitsWidgetPlane(ray: Ray, plane: SectionPlane): boolean {
    const hitPoint = rayPlaneIntersect(ray.origin, ray.direction, plane.origin, plane.normal)
    if (hitPoint === null) return false
    const basis = facePlaneBasis(plane.normal)
    if (basis === null) return false
    const coverage = this.getWidgetCoverage()
    if (coverage === null) return false
    const dx = hitPoint[0] - plane.origin[0]
    const dy = hitPoint[1] - plane.origin[1]
    const dz = hitPoint[2] - plane.origin[2]
    const pu = dx * basis.u[0] + dy * basis.u[1] + dz * basis.u[2]
    const pv = dx * basis.v[0] + dy * basis.v[1] + dz * basis.v[2]
    return (
      pu >= coverage.offsetU - coverage.halfU &&
      pu <= coverage.offsetU + coverage.halfU &&
      pv >= coverage.offsetV - coverage.halfV &&
      pv <= coverage.offsetV + coverage.halfV
    )
  }

  /**
   * Whether `ray` hits the CURRENT (committed) widget — the idle-stage
   * arm-the-drag test. Returns the hit plane plus the grab point's
   * axis-projected distance (the `offsetting` stage's baseline), or null when
   * there is no section or the ray misses the rectangle.
   */
  private _hitWidget(ray: Ray): { plane: SectionPlane; distanceAlongNormal: number } | null {
    const plane = this.getCurrentPlane()
    if (plane === null || !this._rayHitsWidgetPlane(ray, plane)) return null
    return {
      plane,
      distanceAlongNormal: projectRayOntoAxis(ray.origin, ray.direction, plane.origin, plane.normal),
    }
  }

  /** Resolve the placement normal for a hover/click snap: the hovered live
   * world-Object face's plane normal if resolvable, else a horizontal (+Z)
   * plane. Both the genuine ground click and every other non-face snap use
   * +Z; they differ only in the origin's height (see `_resolveOrigin`). A
   * face-aligned normal for an arbitrary edge/vertex snap is a v0.3.0
   * follow-up. */
  private _resolveNormal(snap: Snap): V3 {
    if (snap.elementKind === 'face' && snap.object !== undefined && snap.element !== undefined) {
      try {
        const plane = this.wasmScene.face_plane(snap.object, snap.element)
        return normalizeOrZ([plane[3], plane[4], plane[5]])
      } catch {
        // Not a live world-Object face (e.g. instanced geometry) — fall through.
      }
    }
    return [0, 0, 1]
  }

  /** Resolve the placement origin from a snap:
   *  - **face** → the exact snapped point on the face (coincident, DESIGN §1);
   *  - **genuine empty ground** (`snap.kind === 'ground'`) → the cursor's
   *    ground point AT Z=0, so the horizontal plane sits at the ground itself;
   *  - **any other snap** (vertex / edge / sketch, etc.) → the snap's REAL
   *    position, Z included. Collapsing Z to 0 here was a bug: inference
   *    prefers vertex/edge snaps near corners, so clicking near a raised
   *    face's edge would silently drop the section to the floor instead of
   *    cutting at that height. */
  private _resolveOrigin(snap: Snap): V3 {
    if (snap.elementKind === 'face') return [snap.x, snap.y, snap.z]
    if (snap.kind === 'ground') return [snap.x, snap.y, 0]
    return [snap.x, snap.y, snap.z]
  }

  // ── Placement preview (idle stage only) ─────────────────────────────────

  private _buildPreviewPlane(center: V3, normal: V3): void {
    this._clearPreview()

    const basis = facePlaneBasis(normal)
    if (basis === null) return
    const { u, v } = basis

    const corners: [number, number][] = [
      [-PREVIEW_BASE_HALF, -PREVIEW_BASE_HALF],
      [PREVIEW_BASE_HALF, -PREVIEW_BASE_HALF],
      [PREVIEW_BASE_HALF, PREVIEW_BASE_HALF],
      [-PREVIEW_BASE_HALF, PREVIEW_BASE_HALF],
    ]
    const toLocal = ([cu, cv]: [number, number]): V3 => [
      u[0] * cu + v[0] * cv,
      u[1] * cu + v[1] * cv,
      u[2] * cu + v[2] * cv,
    ]
    const worldCorners = corners.map(toLocal)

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
      color: PREVIEW_COLOR,
      transparent: true,
      opacity: PREVIEW_FILL_OPACITY,
      side: THREE.DoubleSide,
      depthTest: false,
    })
    const fillMesh = new THREE.Mesh(fillGeo, fillMat)

    const outlinePts = new Float32Array(12)
    i = 0
    for (const p of worldCorners) {
      outlinePts[i++] = p[0]
      outlinePts[i++] = p[1]
      outlinePts[i++] = p[2]
    }
    const outlineGeo = new THREE.BufferGeometry()
    outlineGeo.setAttribute('position', new THREE.BufferAttribute(outlinePts, 3))
    const outlineMat = new THREE.LineBasicMaterial({ color: PREVIEW_COLOR, depthTest: false })
    const outline = new THREE.LineLoop(outlineGeo, outlineMat)

    const group = new THREE.Group()
    group.add(fillMesh)
    group.add(outline)
    group.position.set(center[0], center[1], center[2])
    // Placeholder scale — updateDiskScale() corrects it next render frame,
    // same convention as ProtractorTool/SliceTool/RotateTool's own disk
    // widgets. ~4 m fallback distance, at the reference fov/viewport.
    group.scale.setScalar(
      screenConstantWorldHalf(PREVIEW_SCREEN_PX, 4, tanHalfFovRad(LEGACY_REFERENCE_FOV_DEG), LEGACY_REFERENCE_VIEWPORT_HEIGHT_PX),
    )
    this.preview.add(group)
    this.previewPlane = group
  }

  /**
   * Keep the preview quad a constant on-screen size regardless of zoom, fov,
   * or viewport resize — called once per frame by the Viewport render loop
   * (feature-detected, matching ProtractorTool/SliceTool's own
   * `updateDiskScale`), passing the camera's position and a `worldPerPixel`
   * callback derived from the active `CameraRig` (see
   * `ScaleTool.updateGripScale`'s doc comment for the shared derivation).
   * Projection-agnostic (docs/design/camera.md §1) — no longer guarded to
   * `PerspectiveCamera` only. No-op when no preview plane is shown.
   */
  updateDiskScale(camera: THREE.Camera, worldPerPixel: (dist: number) => number): void {
    if (this.previewPlane === null) return
    const dist = camera.position.distanceTo(this.previewPlane.position)
    const scale = screenConstantWorldHalfFromWorldPerPixel(PREVIEW_SCREEN_PX, worldPerPixel(dist))
    this.previewPlane.scale.setScalar(scale)
  }

  private _clearPreview(): void {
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
