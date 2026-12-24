/**
 * Whether what an armed draw gesture is anchored to is still there, asked
 * after an undo or redo (`Tool.onHistoryChanged`). A tool ends its gesture
 * only when the answer is no: committing against a removed or moved face or
 * sketch would be refused after the click. The planes a person picked with
 * no geometry behind them (ground, a lock, a pin) always hold.
 */

import type { V3 } from '../viewport/geoHelpers'
import { parseKernelErrorCode } from '../kernelErrors'
import type { Scene as WasmScene } from '../wasm/loader'
import { planeFromSketch, type DrawPlane } from './drawPlane'
import { FACE_PLANE_EPS_M, worldFacePlane } from './faceDraw'
import type { SketchTarget } from './sketchGesture'

/** Largest difference between two unit normals that still count as one: both
 *  come from the same kernel read, so only rounding separates them. */
const SAME_NORMAL_EPS = 1e-6

function samePlane(at: V3, normal: V3, point: V3, held: V3): boolean {
  const off = normal[0] * (point[0] - at[0]) + normal[1] * (point[1] - at[1]) + normal[2] * (point[2] - at[2])
  return (
    Math.abs(off) <= FACE_PLANE_EPS_M &&
    Math.hypot(normal[0] - held[0], normal[1] - held[1], normal[2] - held[2]) <= SAME_NORMAL_EPS
  )
}

/** The face a gesture is anchored on, as the face stages hold it. */
export interface HeldFace {
  object: bigint
  face: bigint
  normal: V3
  planePoint: V3
}

/** True while the face exists and lies on the plane the gesture froze. */
export function heldFaceStands(scene: WasmScene, held: HeldFace, instance: bigint | null): boolean {
  const now = worldFacePlane(scene, held.object, held.face, instance)
  return now !== null && samePlane(now.point, now.normal, held.planePoint, held.normal)
}

/** True when the Object is there and only the face handle is gone, as after
 *  an edit that split or merged the face. */
export function onlyFaceGone(scene: WasmScene, held: HeldFace): boolean {
  try {
    scene.face_normal(held.object, held.face)
    return false
  } catch (err) {
    return parseKernelErrorCode(err) === 'UnknownFace'
  }
}

/** A frozen plane and where its drawing lands. */
export interface HeldPlane {
  plane: DrawPlane
  target: SketchTarget
}

/** True unless the gesture adopted a sketch that is gone or has left the
 *  frozen plane. */
export function heldPlaneStands(scene: WasmScene, held: HeldPlane): boolean {
  if (held.target.kind !== 'existing') return true
  const now = planeFromSketch(scene, held.target.handle, held.target.instance)
  return now !== null && samePlane(now.origin, now.normal, held.plane.origin, held.plane.normal)
}

/** `held`, or the bare plane when its sketch is gone: a plane a gesture can
 *  still go back to must not name a removed sketch. */
export function withoutStaleSketch(scene: WasmScene, held: HeldPlane): HeldPlane {
  if (heldPlaneStands(scene, held)) return held
  return { plane: held.plane, target: { kind: 'plane', plane: held.plane, instance: held.target.instance } }
}
