/**
 * Shared rig for the PERSPECTIVE end-on-lock red-state oracle (S37, ruling
 * ultra-b54c011e). Real compiled kernel, real SnapService with a perspective
 * aperture basis, a real THREE.PerspectiveCamera handed to the tool the way
 * the Viewport hands it (updateCamera + updateDiskScale), and the tool's own
 * `snapConstraint` feeding every resolve. NOT a test file.
 *
 * The geometries are those of crates/inference/tests/lock_fallback_pin_specs.rs
 * and lock_fallback_oracle_specs.rs: the eye at the origin, the pointer ray
 * along +X, a green (Y) lock through an anchor (x0, 10, 0). The anchor is a
 * corner of a real box (so the first click is a real Endpoint snap, exact in
 * bits); the pointer rays are built directly, not through screen pixels,
 * because those cases put the anchor 90 degrees off the camera axis.
 *
 *   case4  anchor (0.009, 10, 0): the eye is within 1/1000 of the anchor
 *          distance from the lock line (the depth floor): the kernel answers
 *          the anchor. Ruling: RED in perspective too.
 *   case5  anchor (-5, 10, 0): the whole lock line lies behind the eye for
 *          this pointer position: the kernel answers the anchor. RED.
 *   front  anchor (5, 10, 0): the nearest lock point (5, 0, 0) lies in front
 *          of the eye: the kernel answers it. NOT blocked.
 *
 * ASSUMED API (same as endOnRed.kit.ts): `tool.blockedReason()`,
 * `statusHint()` / `hoverHint()` carry the reason, the blocked color in the
 * tool's preview group.
 */

import * as THREE from 'three'
import { SnapService } from '../viewport/snapService'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Scene } from '../wasm/pkg/wasm_api.js'
import { makeBox, type V3 } from './endOnRed.kit'
import type { Snap, SnapConstraint } from './types'

export { END_ON_REASON, hasColor, initKernel, key, type V3 } from './endOnRed.kit'

export const PH = 600
export const FOV = 45

export interface PerspCase {
  name: string
  /** The anchor: a corner of the box that carries it. */
  anchor: V3
  /** True when the ruling makes this geometry red. */
  red: boolean
  /** Where a click commits when it commits (the lock point the kernel gives), when not red. */
  lockPoint?: V3
}

export const CASE4: PerspCase = { name: 'case 4: eye within 1/1000 of the lock line (depth floor)', anchor: [0.009, 10, 0], red: true }
export const CASE5: PerspCase = { name: 'case 5: no lock point in front of the eye', anchor: [-5, 10, 0], red: true }
export const FRONT: PerspCase = { name: 'lock point in front of the eye', anchor: [5, 10, 0], red: false, lockPoint: [5, 0, 0] }

/** The reference box's corner on the lock line's own plane (x = anchor x, the plane the tool freezes
 *  perpendicular to the view: an off-plane corner is not offered under it), and its station (y) along
 *  the green lock. */
export const refCorner = (c: PerspCase): V3 => [c.anchor[0], 4, 0]
export const REF_STATION = 4

/** The eye, always the origin; the pointer ray for the red geometries is +X. */
export const EYE: V3 = [0, 0, 0]
export const PERP_RAY: Ray = { origin: [0, 0, 0], direction: [1, 0, 0] }

export function rayTo(p: V3): Ray {
  const n = Math.hypot(p[0], p[1], p[2])
  return { origin: [0, 0, 0], direction: [p[0] / n, p[1] / n, p[2] / n] }
}

export function perspectiveCamera(): THREE.PerspectiveCamera {
  const cam = new THREE.PerspectiveCamera(FOV, 800 / PH, 0.001, 1000)
  cam.position.set(...EYE)
  cam.up.set(0, 0, 1)
  cam.lookAt(1, 0, 0)
  cam.updateMatrixWorld(true)
  cam.updateProjectionMatrix()
  return cam
}

export const worldPerPixel = (dist: number): number => (2 * dist * Math.tan((FOV * Math.PI) / 360)) / PH

export interface ConstraintTool {
  snapConstraint?: (ray: Ray) => SnapConstraint | null
}

export interface PRig {
  scene: Scene
  svc: SnapService
  cam: THREE.PerspectiveCamera
  preview: THREE.Group
  toasts: string[]
  resolve: (tool: ConstraintTool, ray: Ray) => { snap: Snap | null; ray: Ray }
  free: () => void
}

export function makePerspectiveRig(scene: Scene): PRig {
  const svc = new SnapService(scene as unknown as WasmScene)
  const toasts: string[] = []
  return {
    scene, svc, cam: perspectiveCamera(), preview: new THREE.Group(), toasts,
    resolve: (tool, ray) => {
      const c = tool.snapConstraint?.(ray) ?? null
      const { snap } = svc.resolve(
        ray, PH, { kind: 'perspective', fovYDeg: FOV }, c?.anchor, c?.lockAxis, c?.lockDirection, c?.constraintPlane,
        c?.offPlanePoints, undefined, c?.facesOnly, false, c?.seeThroughPoints, c?.fallbackPlane,
      )
      return { snap, ray }
    },
    free: () => scene.free(),
  }
}

/** The box that carries the anchor at its corner (x0..x0+1, 10..11, 0.5 tall). Returns the object id. */
export function makeAnchorBox(scene: Scene, c: PerspCase): bigint {
  return makeBox(scene, c.anchor[0], c.anchor[1], c.anchor[0] + 1, c.anchor[1] + 1, 0.5)
}

/** The reference box, at station 4 (nearer the eye than the anchor box, so the pointer ray meets it first) with its corner on the lock line's plane, far from every pointer
 *  ray used for the red geometries. */
export function makeRefBox(scene: Scene, c: PerspCase): bigint {
  return makeBox(scene, c.anchor[0], 4, c.anchor[0] + 1, 5, 1)
}
