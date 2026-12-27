/**
 * The frame Scale's box and handles stand in. A shape drawn on a solid's face
 * can only change within that face, so on a face that lies along no world
 * axis the box takes the face's own directions: every handle then stays on
 * the face. Null stands for the world axes, the frame of everything else.
 *
 * A frame is a rotation about the origin, so distances read the same in it.
 */

import type { Scene as WasmScene } from '../wasm/loader'
import type { NodeRef } from '../panels/treeModel'
import type { Ray } from '../viewport/math'
import { allFree, isDraftRef, planeOfCtx } from './planeUnits'

type Vec3 = [number, number, number]

/** The frame's three axes in world coordinates: two in the face, then its
 *  normal. */
export type ScaleFrame = readonly [Vec3, Vec3, Vec3]

const dot = (a: readonly number[], b: readonly number[]): number => a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
const cross = (a: readonly number[], b: readonly number[]): Vec3 => [
  a[1] * b[2] - a[2] * b[1],
  a[2] * b[0] - a[0] * b[2],
  a[0] * b[1] - a[1] * b[0],
]
const unit = (a: Vec3): Vec3 => {
  const l = Math.hypot(a[0], a[1], a[2])
  return [a[0] / l, a[1] / l, a[2] / l]
}

/** The face frame for `nodes`, when they are drawn shapes only, on one plane,
 *  with a face edge among them, and that plane is along no world axis. */
export function faceFrame(scene: WasmScene, nodes: readonly NodeRef[]): ScaleFrame | null {
  if (nodes.length === 0 || !nodes.every(isDraftRef)) return null
  const ctx = nodes[0].ctx
  if (ctx === undefined || !nodes.every((n) => n.ctx === ctx)) return null
  if (nodes.every((n) => allFree(scene, n))) return null
  const plane = planeOfCtx(ctx)
  if (plane === null) return null
  const n = unit(plane.normal)
  // Along a world axis the world box already lies in the plane.
  if (Math.max(Math.abs(n[0]), Math.abs(n[1]), Math.abs(n[2])) > 1 - 1e-9) return null
  // Level across the face, then up its slope.
  const u = unit(cross([0, 0, 1], n))
  return [u, cross(n, u), n]
}

export function toLocal(frame: ScaleFrame | null, p: readonly [number, number, number]): Vec3 {
  if (frame === null) return [p[0], p[1], p[2]]
  return [dot(frame[0], p), dot(frame[1], p), dot(frame[2], p)]
}

export function toWorld(frame: ScaleFrame | null, p: readonly [number, number, number]): Vec3 {
  if (frame === null) return [p[0], p[1], p[2]]
  const [u, v, n] = frame
  return [
    u[0] * p[0] + v[0] * p[1] + n[0] * p[2],
    u[1] * p[0] + v[1] * p[1] + n[1] * p[2],
    u[2] * p[0] + v[2] * p[1] + n[2] * p[2],
  ]
}

export function localRay(frame: ScaleFrame | null, ray: Ray): Ray {
  return frame === null ? ray : { origin: toLocal(frame, ray.origin), direction: toLocal(frame, ray.direction) }
}

/** The row-major 3x4 that scales by `factors` along the frame's axes about
 *  the world point `pivot`. */
export function frameScaleAffine(
  frame: ScaleFrame,
  factors: readonly [number, number, number],
  pivot: readonly [number, number, number],
): [number, number, number, number, number, number, number, number, number, number, number, number] {
  const row = (r: number): [number, number, number, number] => {
    const m = [0, 1, 2].map((c) => frame.reduce((s, axis, i) => s + axis[r] * factors[i] * axis[c], 0))
    return [m[0], m[1], m[2], pivot[r] - dot(m, pivot)]
  }
  return [...row(0), ...row(1), ...row(2)]
}
