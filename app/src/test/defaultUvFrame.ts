/**
 * A stand-in for `scene.face_default_uv_frame` in tests: the lay a solid
 * from an older file keeps (the kernel's `TextureAxes::legacy`), on a solid
 * that never moved. On a level face its axes are u = -Y and v = +X, not the
 * model's own, so a test that passes on it does not lean on the face's axes
 * lining up with the model's.
 */
import type { UvFrameComponents } from '../tools/uvFrameMath'

type V3 = [number, number, number]

export function planarDefaultFrame(normal: V3, worldW: number, worldH: number): UvFrameComponents {
  const cross = (a: V3, b: V3): V3 => [
    a[1] * b[2] - a[2] * b[1],
    a[2] * b[0] - a[0] * b[2],
    a[0] * b[1] - a[1] * b[0],
  ]
  const raw = cross(Math.abs(normal[0]) < 0.9 ? [1, 0, 0] : [0, 1, 0], normal)
  const len = Math.hypot(...raw)
  const u: V3 = [raw[0] / len, raw[1] / len, raw[2] / len]
  const v = cross(normal, u)
  return {
    sx: u[0] / worldW, sy: u[1] / worldW, sz: u[2] / worldW,
    tx: v[0] / worldH, ty: v[1] / worldH, tz: v[2] / worldH,
    u0: 0, v0: 0,
  }
}
