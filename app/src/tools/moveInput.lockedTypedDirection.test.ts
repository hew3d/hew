/**
 * lockedTypedDirection (S37 review finding F6).
 *
 * The helper turns a typed length under an axis lock into a direction: the
 * locked axis, flipped to the side of `base` the cursor is on, and the
 * axis's own POSITIVE direction when the cursor gives no side (on the
 * anchor, or square to the axis, e.g. an end-on lock).
 *
 * "No side" must tolerate float noise. Units are model units, which are
 * meters; the tolerance is the kernel's `tol::MAKING` = 1e-5 m (0.01 mm).
 * A snap on the lock line for a cursor effectively on the anchor can sit at
 * z = 3e-14 (sub-pixel reconstruction noise of either sign); a raw
 * `side < 0` test flips the typed length to -axis on a negative one.
 *
 * EXPECTED RED on the current code for every "noise" row with a negative
 * side and for the exact -1e-5 boundary; the clear-side rows are green.
 */
import { describe, it, expect } from 'vitest'
import { lockedTypedDirection as raw } from './moveInput'

/** The result with -0 normalized to 0, so a fix may negate however it likes. */
function lockedTypedDirection(
  ...args: Parameters<typeof raw>
): [number, number, number] {
  const d = raw(...args)
  return [d[0] + 0, d[1] + 0, d[2] + 0]
}

/** tol::MAKING, in meters. */
const MAKING = 1e-5

const Z: [number, number, number] = [0, 0, 1]
const X: [number, number, number] = [1, 0, 0]
const O: [number, number, number] = [0, 0, 0]

describe('lockedTypedDirection', () => {
  it('a clear positive side keeps the axis', () => {
    expect(lockedTypedDirection(Z, O, [0, 0, 2])).toEqual([0, 0, 1])
    expect(lockedTypedDirection(Z, O, [0, 0, 2 * MAKING])).toEqual([0, 0, 1])
  })

  it('a clear negative side flips the axis', () => {
    expect(lockedTypedDirection(Z, O, [0, 0, -2])).toEqual([0, 0, -1])
    expect(lockedTypedDirection(Z, O, [0, 0, -2 * MAKING])).toEqual([0, 0, -1])
    expect(lockedTypedDirection(X, [1, 1, 1], [-3, 1, 1])).toEqual([-1, 0, 0])
  })

  it('a cursor exactly on the base gives the positive axis', () => {
    expect(lockedTypedDirection(Z, O, O)).toEqual([0, 0, 1])
    expect(lockedTypedDirection(X, [4, 5, 6], [4, 5, 6])).toEqual([1, 0, 0])
  })

  it('float noise of either sign is no side: positive axis', () => {
    for (const noise of [3e-14, -3e-14, 1e-9, -1e-9, 1e-6, -1e-6, 9e-6, -9e-6]) {
      expect(lockedTypedDirection(Z, O, [0, 0, noise]), `z noise ${noise}`).toEqual([0, 0, 1])
    }
  })

  it('noise is measured from the base, not from the origin', () => {
    const base: [number, number, number] = [2, -3, 7]
    for (const noise of [3e-14, -3e-14, -9e-6]) {
      expect(
        lockedTypedDirection(Z, base, [2, -3, 7 + noise]),
        `noise ${noise}`,
      ).toEqual([0, 0, 1])
    }
  })

  it('a side of exactly the tolerance counts as no side (|side| <= tol)', () => {
    expect(lockedTypedDirection(Z, O, [0, 0, -MAKING])).toEqual([0, 0, 1])
    expect(lockedTypedDirection(Z, O, [0, 0, MAKING])).toEqual([0, 0, 1])
  })

  it('only the component along the axis counts as a side', () => {
    // Far off to the side of a Z lock, with a noise-size negative z.
    expect(lockedTypedDirection(Z, O, [5, -7, -3e-14])).toEqual([0, 0, 1])
    // And a real negative z with a big sideways offset still flips.
    expect(lockedTypedDirection(Z, O, [5, -7, -1])).toEqual([0, 0, -1])
  })
})
