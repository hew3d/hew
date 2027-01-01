/**
 * WalkTool — Camera ▸ Walk (docs/design/camera.md §4): the third
 * walkthrough camera tool. Drag from the press point: vertical delta walks
 * forward/back along the HORIZONTAL forward direction, horizontal delta
 * turns (yaw); holding Shift swaps the mapping to strafe (horizontal) and
 * eye-height change (vertical) — SketchUp's own Walk modifier. Eye height is
 * maintained above the ground plane (Z=0) at all times except during a
 * Shift drag, matching the flat-ground assumption this v1 slice makes
 * explicit (no collision/gravity against geometry — a documented scope
 * cut, `pointerRawMove`'s doc + the design).
 *
 * Like Look Around, this is a pure screen-space drag with no "point in the
 * scene" involved, so it drives its gesture off `onPointerRawDown`/
 * `onPointerRawMove` (raw canvas pixels) rather than `onPointerMove`'s
 * `Snap`/`Ray`. Unlike Look Around's INCREMENTAL accumulation, Walk's speed
 * is proportional to net drag distance FROM THE PRESS POINT (SketchUp's own
 * feel: hold and drag further from where you clicked to walk faster) — see
 * `walkDrag`'s doc. The whole press-to-release drag is computed fresh every
 * move from one fixed `baseEye`/`baseYaw`/`baseHeight` (the pose at the
 * START of the current drag, or the tool's construction-time pose before
 * any drag); only a real release COMMITS the live preview as the new base,
 * ready for the next press.
 */

import { t } from '@lingui/core/macro'
import type { Tool, Snap, OnMeasurement } from './types'
import type { Ray } from '../viewport/math'
import { getLengthUnit } from '../settings/units'
import { eyeHeightCapturesKey, eyeHeightHandleKey } from './cameraEyeHeightVcb'
import { openEntryClass, reportTypedEntry, typedEntryBlocked, type EntryClass, typedLengthReadout } from './typedEntry'
import { headingFromForward, forwardFromYawPitch, walkDrag, horizontalBasis, type V3 } from './cameraWalkMath'

/** Turn rate: radians of yaw per CSS pixel of horizontal drag (non-Shift). */
export const WALK_TURN_RAD_PER_PIXEL = 0.0025
/** Move rate: meters per CSS pixel of drag (forward/back, strafe, or
 * height, whichever `walkDrag` selects). A ~200px drag walks ~4 m — brisk
 * but controllable. */
export const WALK_MOVE_M_PER_PIXEL = 0.02
/** Lowest eye height a Shift drag leaves behind for the session: typed
 * entry accepts only heights above zero, and a drag must not do worse. */
const MIN_DRAGGED_EYE_HEIGHT_M = 0.1

export type GetEye = () => V3
export type GetForward = () => V3
export type GetEyeHeight = () => number
export type SetEyeHeight = (height: number) => void
export type ApplyPose = (eye: V3, forward: V3) => void

export class WalkTool implements Tool {
  readonly name = 'Walk'

  private baseEye: V3
  private baseYaw: number
  private baseHeight: number
  /** Mirrors whatever was last applied — `onPointerUp` commits THIS (not a
   * pixel recompute) as the new base, since the browser's pointerup does
   * not itself carry a fresh pixel position through the `Tool` interface. */
  private liveEye: V3
  private liveYaw: number
  private liveHeight: number
  private pressPx = 0
  private pressPy = 0
  private dragging = false
  /** The Shift state the CURRENT drag segment's `pressPx`/`pressPy` anchor
   * was taken under — see `onPointerRawMove`'s re-anchor branch. Only
   * meaningful once `sampledShift` is true (`onPointerRawDown` doesn't
   * carry modifier state, so there is no correct value to seed it with
   * before the drag's first move sample). */
  private shiftActive = false
  private sampledShift = false
  private typed = ''
  /** Eye height at the start of the current drag: the difference at release
   * is what the drag itself raised or lowered. */
  private dragStartHeight = 0
  /** The camera pose as this tool last saw it. A different one at the next
   * gesture means something else moved the view (a standard view, a Scene,
   * Zoom Extents, a file open). */
  private seenEye: V3 = [0, 0, 0]
  private seenForward: V3 = [1, 0, 0]

  constructor(
    private getEye: GetEye,
    private getForward: GetForward,
    private getEyeHeight: GetEyeHeight,
    private setEyeHeight: SetEyeHeight,
    private applyPose: ApplyPose,
    private onEscapeToSelect: () => void,
    private onMeasurement: OnMeasurement = () => { /* no-op */ },
    private onToast: (message: string) => void = () => { /* no-op */ },
  ) {
    this.baseYaw = headingFromForward(getForward())
    this.baseHeight = getEyeHeight()
    const eye = getEye()
    // Eye height maintained above the ground plane (design §4) — snap the
    // seeded eye onto the shared session height immediately, so entering
    // Walk from a tilted Position-Camera/Look-Around pose levels out.
    this.baseEye = [eye[0], eye[1], this.baseHeight]
    this.liveEye = this.baseEye
    this.liveYaw = this.baseYaw
    this.liveHeight = this.baseHeight
    this.remember()
  }

  private remember(): void {
    this.seenEye = [...this.getEye()]
    this.seenForward = [...this.getForward()]
  }

  private catchUpWithCamera(): void {
    const eye = this.getEye()
    const forward = this.getForward()
    const moved =
      eye.some((v, i) => Math.abs(v - this.seenEye[i]) > 1e-9) ||
      forward.some((v, i) => Math.abs(v - this.seenForward[i]) > 1e-9)
    if (moved) this.syncFromCamera()
  }

  private apply(eye: V3, forward: V3): void {
    this.applyPose(eye, forward)
    this.remember()
  }

  /**
   * Re-seed the base pose from the live camera after something OTHER than
   * this tool moved it — Fly (docs/design/fly-navigation.md §5) flies the
   * eye under any tool. The next drag then walks on from where the flight
   * ended, at the height it ended at (a flight up to the second floor
   * leaves Walk walking the second floor; the SESSION eye height is not
   * touched — only a typed value changes that). A drag in progress keeps
   * its press anchor and heading and is shifted by the outside eye delta
   * instead (a flight chorded onto a Walk drag carries the drag along):
   * re-basing it outright would re-apply the drag's whole delta on top of
   * the new base as a jump.
   */
  syncFromCamera(): void {
    const eye = this.getEye()
    if (this.dragging) {
      const d: V3 = [eye[0] - this.liveEye[0], eye[1] - this.liveEye[1], eye[2] - this.liveEye[2]]
      this.baseEye = [this.baseEye[0] + d[0], this.baseEye[1] + d[1], this.baseEye[2] + d[2]]
      this.baseHeight += d[2]
      this.liveEye = [eye[0], eye[1], eye[2]]
      this.liveHeight += d[2]
      this.dragStartHeight += d[2]
      this.remember()
      return
    }
    this.baseYaw = headingFromForward(this.getForward())
    this.baseHeight = eye[2]
    this.baseEye = [eye[0], eye[1], eye[2]]
    this.liveEye = this.baseEye
    this.liveYaw = this.baseYaw
    this.liveHeight = this.baseHeight
    this.remember()
  }

  statusHint(): string {
    return t`Drag up/down to walk forward/back, left/right to turn. Hold Shift to strafe and change height. Esc returns to Select (inside a group or component, Esc leaves that first).`
  }

  // Not used for this tool's own gesture (see the module doc), but the
  // Viewport still resolves and passes a snap/ray for the shared cue layer.
  onPointerMove(_snap: Snap | null, _ray: Ray): void { /* no-op */ }
  onPointerDown(_snap: Snap | null, _ray: Ray): void { /* no-op — real gesture is in the raw hooks */ }

  onPointerRawDown(xPx: number, yPx: number): void {
    // Still dragging means the previous release never arrived.
    this._commit()
    this.catchUpWithCamera()
    this.dragStartHeight = this.baseHeight
    this.pressPx = xPx
    this.pressPy = yPx
    this.dragging = true
    // No modifier state reaches us here (see `sampledShift`'s doc) — the
    // first move of the drag establishes it below without re-anchoring.
    this.sampledShift = false
  }

  onPointerRawMove(xPx: number, yPx: number, buttons: number, mods: { shift: boolean }): void {
    if ((buttons & 1) === 0) {
      this._commit()
      return
    }
    if (!this.dragging) {
      // Button held but no press event reached us first (shouldn't normally
      // happen) — treat this sample as a fresh press so the drag still works.
      this.catchUpWithCamera()
      this.dragStartHeight = this.baseHeight
      this.pressPx = xPx
      this.pressPy = yPx
      this.dragging = true
      this.shiftActive = mods.shift
      this.sampledShift = true
      return
    }
    if (!this.sampledShift) {
      // The drag's first move sample: nothing to re-anchor against yet —
      // `pressPx`/`pressPy` (from onPointerRawDown) are the correct anchor
      // for whatever mapping is in effect from the start of this drag.
      this.shiftActive = mods.shift
      this.sampledShift = true
    } else if (mods.shift !== this.shiftActive) {
      // Shift flips `walkDrag`'s mapping wholesale — the SAME accumulated
      // dx/dy since press means "turn/walk forward" one moment and
      // "strafe/change height" the next. `dx`/`dy` are cumulative since
      // `pressPx`/`pressPy` (by design — Walk's speed is proportional to
      // net drag distance, not per-frame velocity), so reinterpreting them
      // under the new mapping without resetting the anchor reproduces
      // however far the pointer had ALREADY travelled under the OLD
      // mapping as a sudden jump under the new one (e.g. a long forward
      // walk's accumulated `dy` instantly reread as a multi-metre height
      // change the instant Shift is pressed) — playtest finding 3, the
      // camera "jumping a large random-looking distance" mid-gesture.
      // Re-anchor from the CURRENT live pose/pointer position exactly as a
      // release+re-press would, so the new mapping starts at a zero delta
      // and grows smoothly from here.
      this.baseEye = this.liveEye
      this.baseYaw = this.liveYaw
      this.baseHeight = this.liveHeight
      this.pressPx = xPx
      this.pressPy = yPx
      this.shiftActive = mods.shift
    }
    const dx = xPx - this.pressPx
    const dy = yPx - this.pressPy
    const delta = walkDrag(dx, dy, WALK_TURN_RAD_PER_PIXEL, WALK_MOVE_M_PER_PIXEL, mods.shift)
    const yaw = this.baseYaw + delta.yawDeltaRad
    const { forward, right } = horizontalBasis(yaw)
    const height = this.baseHeight + delta.heightDeltaM
    const eye: V3 = [
      this.baseEye[0] + forward[0] * delta.forwardDeltaM + right[0] * delta.strafeDeltaM,
      this.baseEye[1] + forward[1] * delta.forwardDeltaM + right[1] * delta.strafeDeltaM,
      height,
    ]
    this.liveEye = eye
    this.liveYaw = yaw
    this.liveHeight = height
    this.apply(eye, forwardFromYawPitch(yaw, 0))
  }

  onPointerUp(_snap: Snap | null, _ray: Ray): void {
    this._commit()
  }

  onPointerCancel(): void {
    this._commit()
  }

  /** Commits the live drag preview as the new base pose, and carries a
   * Shift drag's height change over to the session-shared value so Position
   * Camera/Look Around pick it up too. Only the change carries over: the
   * altitude a flight left the eye at is not an eye height. */
  private _commit(): void {
    if (!this.dragging) return
    this.dragging = false
    this.baseEye = this.liveEye
    this.baseYaw = this.liveYaw
    this.baseHeight = this.liveHeight
    const raised = this.liveHeight - this.dragStartHeight
    if (Math.abs(raised) < 1e-9) return
    const session = this.getEyeHeight()
    const next = this.dragStartHeight === session ? this.liveHeight : session + raised
    this.setEyeHeight(Math.max(next, Math.min(MIN_DRAGGED_EYE_HEIGHT_M, session)))
  }

  onKey(ev: KeyboardEvent): void {
    if (ev.key === 'Escape') {
      this.cancel()
      this.onEscapeToSelect()
      return
    }
    const { typed, committed, readout, refusal, blocked } = eyeHeightHandleKey(this.typed, ev.key, getLengthUnit())
    this.typed = typed
    if (refusal !== null) this.onToast(refusal)
    if (committed !== null) {
      this.catchUpWithCamera()
      this.setEyeHeight(committed)
      this.dragStartHeight = committed
      this.baseHeight = committed
      this.baseEye = [this.baseEye[0], this.baseEye[1], committed]
      this.liveEye = this.baseEye
      this.liveHeight = committed
      this.apply(this.baseEye, forwardFromYawPitch(this.baseYaw, 0))
    }
    reportTypedEntry(this.onMeasurement, readout, blocked)
  }

  capturingInput(): boolean {
    return this.typed !== ''
  }

  typedEntryClass(): EntryClass | null {
    return openEntryClass(this.typed, 'length')
  }

  showTypedEntry(): void {
    reportTypedEntry(this.onMeasurement, typedLengthReadout(this.typed, getLengthUnit()), typedEntryBlocked(this.typed, 'length'))
  }

  capturesKey(key: string): boolean {
    return eyeHeightCapturesKey(this.typed, key)
  }

  cancel(): void {
    this.dragging = false
    this.typed = ''
    this.onMeasurement('')
  }
}
