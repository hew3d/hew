/** readTextureSize reads a bare number in the display unit it is given. */
import { describe, it, expect } from 'vitest'
import { readTextureSize } from './typedEntry'

const size = (width: string, height: string, unit: 'm' | 'cm' | 'mm' | 'dec_in') => {
  const r = readTextureSize(width, height, unit)
  if (r.kind !== 'ok') throw new Error(`not ok: ${r.kind}`)
  return [r.width, r.height]
}

describe('readTextureSize in the display unit', () => {
  it.each([
    ['m', 50, 20],
    ['cm', 0.5, 0.2],
    ['mm', 0.05, 0.02],
    ['dec_in', 1.27, 0.508],
  ] as const)('reads a bare number as %s', (unit, width, height) => {
    const [w, h] = size('50', '20', unit)
    expect(w).toBeCloseTo(width, 9)
    expect(h).toBeCloseTo(height, 9)
  })

  it('a typed unit wins over the display unit', () => {
    const [w, h] = size('600mm', '2 m', 'cm')
    expect(w).toBeCloseTo(0.6, 9)
    expect(h).toBeCloseTo(2, 9)
  })

  it('an empty box is a missing size and text is unreadable, in any unit', () => {
    expect(readTextureSize('', '1', 'mm')).toEqual({ kind: 'notPositive' })
    expect(readTextureSize('1', '0', 'mm')).toEqual({ kind: 'notPositive' })
    expect(readTextureSize('1+1', '', 'mm')).toEqual({ kind: 'unreadable', value: '1+1' })
  })
})
