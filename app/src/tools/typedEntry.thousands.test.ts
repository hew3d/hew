/**
 * A comma is a decimal mark wherever a box takes one value, so "1,000" reads
 * as 1, not one thousand. Boxes that take two values split at the comma.
 */
import { describe, it, expect } from 'vitest'
import { parseDimensionsToMeters, parseLengthToMeters } from '../settings/units'
import { parseBareNumberWith } from '../units/lengthParse'
import { parseUnits } from '../units/unitsApi'
import { parseFovEntry } from '../viewport/fovUnits'
import { parseCurveInput } from './curveInput'
import { typedAmount } from './DeformTool'
import { editLengthBuffer, editNumericBuffer, parseDistance, parseScaleOrRotate } from './moveInput'
import { editShapeBuffer, parseAngleBuffer, parseRatioBuffer } from './shapeInput'
import { parseAngle, typeInto } from './typedEntry'

const typed = (edit: (buf: string, key: string) => string): string =>
  [...'1,000'].reduce((buf, key) => typeInto(buf, key, edit), '')

describe('"1,000" in a box that takes one value', () => {
  it('keeps every typed character', () => {
    expect(typed((b, k) => editLengthBuffer(b, k, 'm'))).toBe('1,000')
    expect(typed(editNumericBuffer)).toBe('1,000')
    expect(typed((b, k) => editShapeBuffer(b, k, 'm'))).toBe('1,000')
  })

  it('reads as 1 in a length, in the current or a typed unit', () => {
    expect(parseLengthToMeters('1,000', 'm')).toBe(1)
    expect(parseLengthToMeters('1,000', 'mm')).toBe(0.001)
    expect(parseLengthToMeters('1,000 mm', 'm')).toBe(0.001)
  })

  it('reads as 1 in every language a plugin can ask hew.units.parse in', () => {
    for (const locale of ['en', 'de', 'ar', 'ar-u-nu-latn']) {
      expect(parseBareNumberWith('1,000', locale), locale).toBe(1)
      expect(parseUnits('1,000', { format: 'm', precision: 2, locale }), locale).toBe(1)
    }
  })

  it('reads as 1 in the number, angle, percent, scale and view angle boxes', () => {
    expect(parseDistance('1,000')).toBe(1)
    expect(parseAngle('1,000')).toBe(1)
    expect(parseAngleBuffer('1,000')?.degrees).toBe(1)
    expect(parseRatioBuffer('1,000')).toBe(0.01)
    expect(typedAmount('twist', '1,000')).toBeCloseTo(Math.PI / 180, 12)
    expect(typedAmount('taper', '1,000')).toBe(0.01)
    expect(parseScaleOrRotate('1,000', 'scale')).toEqual({ mode: 'scale', value: 1 })
    expect(parseFovEntry('1,000')).toEqual({ fovDeg: 1 })
    expect(parseCurveInput('1,000', 'm', false)).toEqual({ kind: 'length', meters: 1 })
  })
})

describe('"1,000" in a box that takes two values', () => {
  it('is split at the comma, never read as one thousand', () => {
    // A width of 1 and a depth of 0: refused.
    expect(parseDimensionsToMeters('1,000', 'm')).toBeNull()
    expect(parseDimensionsToMeters('2,500', 'm')).toEqual([2, 500])
    expect(parseCurveInput('1,000', 'm')).toEqual({ kind: 'pair', a: 1, b: 0 })
  })
})
