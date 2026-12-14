/**
 * The end-on lock's blocked state (refusal `LockEndOn`, ledger row
 * `lock_end_on`, class prevented).
 *
 * An arrow lock can leave the pointer no say in how far along the lock a
 * point lies, in any projection. In a parallel view the lock line runs
 * straight at the viewer (blue in a Top view, green in a Front view, red in
 * a side view), so every point of it sits under the anchor's own pixel. In
 * perspective the same happens when the lock line passes through the eye:
 * it projects to a single point. And in perspective a lock line can lie
 * wholly behind the eye, with no point in front for the pointer to reach.
 * In each case the kernel answers the anchor itself (`lock_fallback_point`
 * in the inference crate); where the lock gives a point in front, it
 * answers that point and nothing is blocked. A click on the anchor would
 * place nothing, so the tool shows the state before the click instead:
 * the blocked color, an X at the anchor, and the reason in the status bar
 * and beside the cursor. The click does nothing. Typing a
 * length still commits along the lock, and pointing at something (a corner,
 * an edge, a face) still takes that point's station, which is never blocked.
 *
 * The predicate reads only what a tool already receives, with no wasm-api
 * field: the kernel's no-winner fallback is the one locked answer that is an
 * `on-axis` snap with no source and no `projectedFrom`. When it is the
 * anchor itself and the pick ray is not over the anchor, the lock is end-on.
 * (A ray over the anchor is the other way a locked answer lands there: a
 * click on the anchor, which each tool already reads as finish or no move.)
 *
 * Known limitation: Line reads a click on a held endpoint snap of its last
 * point as a click on that point only within 16 px (`SNAP_BREAK_RADIUS_PX`),
 * while the snap service widens its break radius for a touch pointer, so on
 * touch a held snap past 16 px can still toast.
 */

import * as THREE from 'three'
import type { Ray } from './math'
import { screenConstantWorldHalfFromWorldPerPixel } from './math'
import type { Snap } from '../tools/types'
import { cueColors, crossGeometry } from '../tools/FollowMeTool'
import { FROM_POINT_FALLBACK_TOLERANCE_M, FROM_POINT_SNAP_PX } from '../tools/referenceLines'
import { friendlyErrorText } from '../kernelErrors'

type V3 = readonly [number, number, number]

/** The X's least half-size (meters), for a degenerate viewport only. */
const MIN_MARKER_M = 1e-5

/** The blocked X's size on screen (pixels, half-width), as Follow Me's
 *  refused badge. */
const MARKER_PX = 24

/** The refusal, minted in the "Code: detail" form every refusal takes, so
 *  its copy comes from the one table (`kernelErrors.ts`) and the ledger's
 *  scrape finds the code here. Never thrown: the state prevents the act. */
function lockEndOnRefusal(): Error {
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- refusal code and log detail, not copy
  return new Error('LockEndOn: the lock line runs along the view')
}

/** The reason the blocked state shows, in the person's language. */
export function lockEndOnReason(): string {
  return friendlyErrorText(lockEndOnRefusal())
}

/** Whether `ray` passes within `radius` of `p`, in front of its origin. */
function rayPassesOver(ray: Ray, p: V3, radius: number): boolean {
  const d = ray.direction
  const dLen = Math.hypot(d[0], d[1], d[2])
  if (!(dLen > 0)) return false
  const w = [p[0] - ray.origin[0], p[1] - ray.origin[1], p[2] - ray.origin[2]]
  const t = (w[0] * d[0] + w[1] * d[1] + w[2] * d[2]) / dLen
  if (t < 0) return false
  const off = Math.sqrt(Math.max(0, w[0] * w[0] + w[1] * w[1] + w[2] * w[2] - t * t))
  return off <= radius
}

/**
 * True when a held lock is seen end-on: `snap` is the kernel's no-winner
 * fallback, it is `anchor` itself, and `ray` is not over the anchor (within
 * `onAnchorRadius`, world meters). The caller asks only while a lock is
 * held. Any reference under the cursor comes back with another kind, a
 * source or a `projectedFrom`, so it is never blocked.
 */
export function lockEndOnBlocked(snap: Snap | null, anchor: V3, ray: Ray, onAnchorRadius: number): boolean {
  if (snap === null || snap.kind !== 'on-axis') return false
  if (
    snap.projectedFrom !== undefined || snap.object !== undefined || snap.instance !== undefined ||
    snap.element !== undefined || snap.sketch !== undefined || snap.sketchRegion !== undefined ||
    snap.sketchCurve !== undefined
  ) {
    return false
  }
  // The kernel's end-on fallback IS the anchor it was sent, bit for bit.
  // A point merely near it is some other construction (the degenerate
  // segment gate's business), not this state.
  if (snap.x !== anchor[0] || snap.y !== anchor[1] || snap.z !== anchor[2]) return false
  return !rayPassesOver(ray, anchor, onAnchorRadius)
}

/**
 * One tool's end-on state and its cue: whether it is on, the blocked X at
 * the anchor (held at a constant size on screen and turned to the viewer),
 * and the on-anchor radius the predicate uses, the same screen distance a
 * click on the last point is read by (`ReferenceLines.tolerance`).
 */
export class LockEndOnCue {
  private on = false
  private marker: THREE.Mesh | null = null
  private camera: THREE.Camera | null = null
  private worldPerPixel: ((dist: number) => number) | null = null

  /** Whether the blocked state is on. */
  get blocked(): boolean {
    return this.on
  }

  /** The reason while the state is on, else null. */
  reason(): string | null {
    return this.on ? lockEndOnReason() : null
  }

  /** Live pixel scale (`Tool.updateDiskScale`): sizes the X and the radius. */
  updateScale(camera: THREE.Camera, worldPerPixel: (dist: number) => number): void {
    this.camera = camera
    this.worldPerPixel = worldPerPixel
    if (this.marker !== null) this._fit(this.marker)
  }

  /** The world radius within which the pick ray counts as over `at`. */
  radius(at: V3): number {
    if (this.camera === null || this.worldPerPixel === null) return FROM_POINT_FALLBACK_TOLERANCE_M
    const c = this.camera.position
    return this.worldPerPixel(Math.hypot(at[0] - c.x, at[1] - c.y, at[2] - c.z)) * FROM_POINT_SNAP_PX
  }

  /** Re-judge the state for this pointer event (`lock` false: no lock held,
   *  never blocked) and return it.
   *  Draws nothing. */
  judge(lock: boolean, snap: Snap | null, anchor: V3, ray: Ray): boolean {
    this.on = lock && lockEndOnBlocked(snap, anchor, ray, this.radius(anchor))
    return this.on
  }

  /** The state is over (the gesture ended, the lock changed). */
  clear(group?: THREE.Object3D): void {
    this.on = false
    this.hide(group)
  }

  /** Draw the blocked X at `at` in `group` (replacing any earlier one). */
  show(group: THREE.Object3D, at: V3): void {
    this.hide(group)
    const material = new THREE.MeshBasicMaterial({ color: cueColors().blocked, depthTest: false, side: THREE.DoubleSide })
    const mesh = new THREE.Mesh(crossGeometry(), material)
    mesh.position.set(at[0], at[1], at[2])
    mesh.scale.setScalar(FROM_POINT_FALLBACK_TOLERANCE_M)
    // Above the rubber band and the cue layer's guide line, as Follow Me's
    // badge.
    mesh.renderOrder = 999
    this._fit(mesh)
    group.add(mesh)
    this.marker = mesh
  }

  /** Remove and dispose the X, if drawn (from `group`, or its own parent). */
  hide(group?: THREE.Object3D): void {
    const m = this.marker
    if (m === null) return
    ;(group ?? m.parent)?.remove(m)
    m.geometry.dispose()
    ;(m.material as THREE.Material).dispose()
    this.marker = null
  }

  private _fit(m: THREE.Mesh): void {
    if (this.camera === null || this.worldPerPixel === null) return
    m.quaternion.copy(this.camera.quaternion)
    const dist = this.camera.position.distanceTo(m.position)
    m.scale.setScalar(screenConstantWorldHalfFromWorldPerPixel(MARKER_PX, this.worldPerPixel(dist), MIN_MARKER_M))
  }
}
