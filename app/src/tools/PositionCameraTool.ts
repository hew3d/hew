/**
 * PositionCameraTool — Camera ▸ Position Camera (docs/design/camera.md §4):
 * the first of the three real "walkthrough" camera tool classes (Orbit/Pan/
 * Zoom stay mouseButtons remaps on `OrbitControls`, never real `Tool`s).
 *
 * Gesture: a plain CLICK places the eye `eyeHeight` above the clicked point,
 * looking horizontally along whatever heading the camera had just before the
 * click (`positionCameraClick`); a DRAG places the eye above the PRESS point
 * and looks toward the RELEASE point in true 3D — not flattened to
 * horizontal, so dragging onto a raised feature looks AT it
 * (`positionCameraDrag`). Both endings auto-switch the active tool to Look
 * Around (SketchUp's own behavior) via `onAutoSwitchToLookAround`.
 *
 * Click vs. drag is decided at `onPointerUp` by how far the pointer moved on
 * SCREEN since the press (`onPointerRawDown`/`onPointerScreenMove`), the same
 * threshold every other drag uses. World distance cannot decide it: the
 * press itself moves the camera, so an unmoved pointer resolves to a
 * different point at release, and zoomed out a pixel of hand movement is
 * many centimetres. With no screen position (a caller that sends none) the
 * world distance against `POSITION_CAMERA_DRAG_THRESHOLD_M` decides.
 * `onPointerMove` while pressed applies a LIVE preview via the drag math (so
 * the view visibly tracks the cursor while dragging); `onPointerUp`
 * recomputes the FINAL pose fresh (click or drag) from the press/release
 * points themselves.
 *
 * Eye height (VCB, `cameraEyeHeightVcb.ts`) is session-shared: the
 * `getEyeHeight`/`setEyeHeight` callbacks read/write a value Viewport.tsx
 * keeps in a closure variable spanning all three camera tools, per design
 * §4 ("the value persists for the session and is shared with Walk/Look
 * Around").
 */

import { t } from '@lingui/core/macro'
import type { Tool, Snap, OnMeasurement } from './types'
import type { Ray } from '../viewport/math'
import { getLengthUnit } from '../settings/units'
import { exceedsDragThreshold } from '../viewport/dragMove'
import { eyeHeightCapturesKey, eyeHeightHandleKey } from './cameraEyeHeightVcb'
import { openEntryClass, reportTypedEntry, typedEntryBlocked, type EntryClass, typedLengthReadout } from './typedEntry'
import { positionCameraClick, positionCameraDrag, type V3 } from './cameraWalkMath'

/** World-space movement (meters) that counts as a drag when no screen
 * position is known. */
export const POSITION_CAMERA_DRAG_THRESHOLD_M = 0.05

export type GetForward = () => V3
export type GetEyeHeight = () => number
export type SetEyeHeight = (height: number) => void
export type ApplyPose = (eye: V3, forward: V3) => void

function toV3(snap: Snap): V3 {
  return [snap.x, snap.y, snap.z]
}

function dist(a: V3, b: V3): number {
  return Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2])
}

export class PositionCameraTool implements Tool {
  readonly name = 'Position Camera'

  private pressPoint: V3 | null = null
  /** The camera's forward direction snapshotted at press — the heading a
   * plain click preserves (design §4). */
  private preClickForward: V3 = [1, 0, 0]
  /** Where the press was on screen, and where the pointer is now. */
  private pressScreen: [number, number] | null = null
  private screen: [number, number] | null = null
  private typed = ''

  constructor(
    private getForward: GetForward,
    private getEyeHeight: GetEyeHeight,
    private setEyeHeight: SetEyeHeight,
    private applyPose: ApplyPose,
    private onAutoSwitchToLookAround: () => void,
    private onEscapeToSelect: () => void,
    private onMeasurement: OnMeasurement = () => { /* no-op */ },
    private onToast: (message: string) => void = () => { /* no-op */ },
  ) {}

  statusHint(): string {
    return t`Click to stand there, facing your current view — or drag to look toward where you release. Type a height + Enter to set eye height. Esc returns to Select (inside a group or component, Esc leaves that first).`
  }

  onPointerMove(snap: Snap | null, _ray: Ray): void {
    if (this.pressPoint === null || snap === null) return
    const { eye, forward } = positionCameraDrag(this.pressPoint, toV3(snap), this.getEyeHeight(), this.preClickForward)
    this.applyPose(eye, forward)
  }

  onPointerDown(snap: Snap | null, _ray: Ray): void {
    this.pressScreen = null
    this.screen = null
    if (snap === null) return
    this.pressPoint = toV3(snap)
    this.preClickForward = this.getForward()
    const { eye, forward } = positionCameraClick(this.pressPoint, this.getEyeHeight(), this.preClickForward)
    this.applyPose(eye, forward)
  }

  onPointerRawDown(xPx: number, yPx: number): void {
    this.pressScreen = [xPx, yPx]
    this.screen = [xPx, yPx]
  }

  onPointerScreenMove(xPx: number, yPx: number): void {
    this.screen = [xPx, yPx]
  }

  /** A move with the button up means the release never arrived. */
  onPointerButtons(buttons: number): void {
    if ((buttons & 1) === 0) this.pressPoint = null
  }

  onPointerCancel(): void {
    this.pressPoint = null
  }

  private isDrag(press: V3, release: V3): boolean {
    const d = dist(press, release)
    if (this.pressScreen === null || this.screen === null) return d >= POSITION_CAMERA_DRAG_THRESHOLD_M
    // A drag that comes back to the same point has nothing to look toward.
    return d > 1e-9 && exceedsDragThreshold(...this.pressScreen, ...this.screen)
  }

  onPointerUp(snap: Snap | null, _ray: Ray): void {
    if (this.pressPoint === null) return
    const press = this.pressPoint
    this.pressPoint = null
    const release = snap !== null ? toV3(snap) : press
    const eyeHeight = this.getEyeHeight()
    const { eye, forward } =
      this.isDrag(press, release)
        ? positionCameraDrag(press, release, eyeHeight, this.preClickForward)
        : positionCameraClick(press, eyeHeight, this.preClickForward)
    this.applyPose(eye, forward)
    this.onAutoSwitchToLookAround()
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
    if (committed !== null) this.setEyeHeight(committed)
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
    this.pressPoint = null
    this.typed = ''
    this.onMeasurement('')
  }
}
