/**
 * Far from the origin, an undo that enlarges a small tilted face in its own
 * plane leaves it under the anchor.
 */
import { describe, expect, it } from 'vitest'
import { stillUnderAnchor } from './heldOutline'

function square(at: number, tilt: number, side: number): Float32Array {
  const u = [Math.cos(tilt), Math.sin(tilt), 0]
  const n = [-Math.sin(tilt) * 0.6, Math.cos(tilt) * 0.6, 0.8]
  const v = [n[1] * u[2] - n[2] * u[1], n[2] * u[0] - n[0] * u[2], n[0] * u[1] - n[1] * u[0]]
  const out: number[] = []
  for (const [a, b] of [[-1, -1], [1, -1], [1, 1], [-1, 1]]) {
    for (let k = 0; k < 3; k++) out.push(at + (side / 2) * (a * u[k] + b * v[k]))
  }
  return new Float32Array(out)
}

describe('stillUnderAnchor far from the origin', () => {
  it('holds for a small face enlarged, and shrunk back, in its plane', () => {
    const lost: number[] = []
    for (let i = 1; i <= 60; i++) {
      const small = square(100, i * 0.1, 0.1)
      const big = square(100, i * 0.1, 5)
      if (!stillUnderAnchor(small, big, [100, 100, 100])) lost.push(i)
      if (!stillUnderAnchor(big, small, [100, 100, 100])) lost.push(-i)
    }
    expect(lost).toEqual([])
  })
})
