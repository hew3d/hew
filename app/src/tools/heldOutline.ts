/**
 * heldOutline: is the shape a drag was started on still there? An undo or
 * redo between the two clicks can remove it, move it, or only resize it (a
 * line drawn across it is gone). Judged on the outlines, read before and
 * after, so a frame or handle change does not matter.
 *
 * Outlines are flat world `[x,y,z, …]` loops, single precision as the kernel
 * hands them out.
 */

import { pickMargin, type Vec3 } from './profilePick'

type Loop = ArrayLike<number>

const at = (l: Loop, i: number): Vec3 => [l[i * 3], l[i * 3 + 1], l[i * 3 + 2]]
const count = (l: Loop): number => Math.floor(l.length / 3)
const sub = (a: Vec3, b: Vec3): Vec3 => [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
const dot = (a: Vec3, b: Vec3): number => a[0] * b[0] + a[1] * b[1] + a[2] * b[2]

/** The same corners, whichever one the loop starts at. */
export function sameOutline(a: Loop, b: Loop): boolean {
  const n = count(a)
  if (n === 0 || n !== count(b)) return false
  for (let i = 0; i < n; i++) {
    const p = at(a, i)
    const tol = pickMargin(p)
    let found = false
    for (let j = 0; j < n && !found; j++) {
      const d = sub(at(b, j), p)
      found = Math.hypot(d[0], d[1], d[2]) <= tol
    }
    if (!found) return false
  }
  return true
}

/** Whether `now` is still the thing grabbed at `anchor` when its outline was
 *  `before`: unchanged, or resized in its own plane with the anchor still on
 *  it. False once it moved off that plane or out from under the anchor. */
export function stillUnderAnchor(before: Loop, now: Loop, anchor: Vec3): boolean {
  if (sameOutline(before, now)) return true
  const n = count(now)
  const m = count(before)
  if (n < 3 || m < 3) return false
  // The plane of the larger outline (Newell's normal: any outline, convex or
  // not). A small loop's rounding, stretched over a large one, reads as a tilt.
  const newell = (l: Loop): Vec3 => {
    const base = at(l, 0)
    const out: Vec3 = [0, 0, 0]
    for (let i = 0, k = count(l); i < k; i++) {
      const p = sub(at(l, i), base)
      const q = sub(at(l, (i + 1) % k), base)
      out[0] += p[1] * q[2] - p[2] * q[1]
      out[1] += p[2] * q[0] - p[0] * q[2]
      out[2] += p[0] * q[1] - p[1] * q[0]
    }
    return out
  }
  const was = newell(before)
  const is = newell(now)
  const grown = Math.hypot(...is) > Math.hypot(...was)
  const [big, small, normal] = grown ? [now, before, is] : [before, now, was]
  const base = at(big, 0)
  const len = Math.hypot(normal[0], normal[1], normal[2])
  if (len === 0) return false
  for (let i = 0, k = count(small); i < k; i++) {
    const p = at(small, i)
    if (Math.abs(dot(sub(p, base), normal)) / len > pickMargin(p)) return false
  }
  // In-plane: drop the normal's largest axis and test the anchor.
  const abs = normal.map(Math.abs)
  const drop = abs[0] >= abs[1] && abs[0] >= abs[2] ? 0 : abs[1] >= abs[2] ? 1 : 2
  const [u, v] = drop === 0 ? [1, 2] : drop === 1 ? [0, 2] : [0, 1]
  const tol = pickMargin(anchor)
  let inside = false
  for (let i = 0, j = n - 1; i < n; j = i++) {
    const a = at(now, i)
    const b = at(now, j)
    const ab = sub(b, a)
    const l2 = dot(ab, ab)
    const s = l2 > 0 ? Math.max(0, Math.min(1, dot(sub(anchor, a), ab) / l2)) : 0
    const off = sub(anchor, [a[0] + ab[0] * s, a[1] + ab[1] * s, a[2] + ab[2] * s])
    if (Math.hypot(off[0], off[1], off[2]) <= tol) return true // on the outline
    if ((a[v] > anchor[v]) !== (b[v] > anchor[v]) &&
        anchor[u] < ((b[u] - a[u]) * (anchor[v] - a[v])) / (b[v] - a[v]) + a[u]) inside = !inside
  }
  return inside
}
