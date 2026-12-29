/** A move found for a very small shape must be a real one. */
import { describe, expect, it } from 'vitest'
import { moveBackBetween } from './shapeMove'

type M3 = number[][]
const UNIT = [1, 0, 0, 0, 1, 0, 0, 0, 1]

/** The middles of the edges of a box of half sizes `h`, about the origin. */
function boxMarks(h: number[]): number[] {
  const out: number[] = []
  const s = [-1, 1]
  for (const a of s) for (const b of s) out.push(a * h[0], b * h[1], 0, a * h[0], 0, b * h[2], 0, a * h[1], b * h[2])
  return out
}

/** `m` on every point, plus a move, as the mesh stores it (single precision). */
function moved(points: number[], m: M3, t = [0, 0, 0]): number[] {
  const out: number[] = []
  for (let i = 0; i < points.length; i += 3) {
    for (let r = 0; r < 3; r++) {
      out.push(Math.fround(m[r][0] * points[i] + m[r][1] * points[i + 1] + m[r][2] * points[i + 2] + t[r]))
    }
  }
  return out
}

const spin = (deg: number): M3 => {
  const [c, s] = [Math.cos((deg * Math.PI) / 180), Math.sin((deg * Math.PI) / 180)]
  return [[c, -s, 0], [s, c, 0], [0, 0, 1]]
}
const times = (a: M3, b: M3): M3 => a.map((r) => [0, 1, 2].map((c) => r[0] * b[0][c] + r[1] * b[1][c] + r[2] * b[2][c]))
/** 30% along the diagonal of x and y. */
const DIAGONAL: M3 = [[1.15, 0.15, 0], [0.15, 1.15, 0], [0, 0, 1]]
const SHEAR: M3 = [[1, 0.2, 0], [0, 1, 0], [0, 0, 1]]

describe('a small shape', () => {
  it.each([1e-4, 3e-4, 1e-3, 5e-3])('half %d m: a shear or a stretch off its axes finds no move', (h) => {
    const then = boxMarks([h, h, h])
    expect(moveBackBetween(moved(then, SHEAR), then, UNIT)).toBeNull()
    expect(moveBackBetween(moved(then, DIAGONAL), then, UNIT)).toBeNull()
  })

  it.each([1e-4, 1e-3, 5e-3])('half %d m, away from the origin: stretched along its own side and turned, the turn is undone', (h) => {
    const q = spin(30)
    // Already turned 30 degrees when recorded: its own sides are not the world's.
    const then = moved(boxMarks([h, 2 * h, 3 * h]), q, [2, 1, 0])
    const own: M3 = times(times(q, [[1.5, 0, 0], [0, 1, 0], [0, 0, 1]]), spin(-30))
    const about = then.map((v, i) => v - [2, 1, 0][i % 3])
    const now = moved(about, times(spin(20), own), [3, 0, 0])
    const back = moveBackBetween(now, then, [...[0, 1, 2].flatMap((c) => q.map((r) => r[c]))])
    expect(back).not.toBeNull()
    const undo = spin(-20)
    // The single-precision points say no more than this about the turn.
    for (let r = 0; r < 3; r++) for (let c = 0; c < 3; c++) expect(Math.abs(back![4 * r + c] - undo[r][c])).toBeLessThan(1e-5 / h)
  })

  it('a difference under 0.01 mm is no reason to refuse', () => {
    const then = boxMarks([2e-3, 2e-3, 2e-3])
    const slight: M3 = [[1.5, 0.002, 0], [0, 1, 0], [0, 0, 1]]
    expect(moveBackBetween(moved(then, slight), then, UNIT)).not.toBeNull()
  })
})
