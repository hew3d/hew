/**
 * The two rules of the shared typed-value editors: a comma is a decimal mark
 * wherever the box takes one value, and the digit typed after a refused value
 * replaces it.
 */
import { describe, expect, it } from 'vitest'
import { parseLengthToMeters, typedLengthReadout } from '../settings/units'
import { parseFovEntry } from '../viewport/fovUnits'
import { editCurveBuffer, parseArrayInput, parseCurveInput } from './curveInput'
import { editArrayBuffer, editLengthBuffer, editNumericBuffer, isLengthInputKey, parseDistance, parseScaleOrRotate } from './moveInput'
import { editShapeBuffer, parseAngleBuffer, parseRatioBuffer } from './shapeInput'
import { keptEntry, noteTypedAttempt, parseAngle, typeDims, typeInto } from './typedEntry'

const typed = (text: string, edit: (buf: string, key: string) => string, from = ''): string =>
  [...text].reduce((buf, key) => typeInto(buf, key, edit), from)
const length = (buf: string, key: string): string => editLengthBuffer(buf, key, 'm')

describe('a comma in a box that takes one value', () => {
  it('is kept as typed and read as a decimal mark', () => {
    expect(isLengthInputKey(',')).toBe(true)
    expect(typed('2,5', length)).toBe('2,5')
    expect(typed(',5', length)).toBe(',5')
    expect(typed('2,5', editNumericBuffer)).toBe('2,5')
    expect(typed('2,5°', (b, k) => editShapeBuffer(b, k, 'm'))).toBe('2,5°')
    expect(parseLengthToMeters('2,5', 'm')).toBe(2.5)
    expect(parseLengthToMeters('2,5cm', 'm')).toBeCloseTo(0.025, 12)
    expect(parseDistance('2,5')).toBe(2.5)
    expect(parseAngle('22,5°')).toBe(22.5)
    expect(parseAngleBuffer('22,5')?.degrees).toBe(22.5)
    expect(parseRatioBuffer('12,5%')).toBe(0.125)
    expect(parseScaleOrRotate('1,5x', 'rotate')).toEqual({ mode: 'scale', value: 1.5 })
    expect(parseFovEntry('37,5')).toEqual({ fovDeg: 37.5 })
    expect(typedLengthReadout('2,5', 'm')).toBe('2,5 m')
  })

  it('is refused when there are two decimal marks', () => {
    for (const text of ['1,000.5', '2,5,3', '2.5,3']) {
      expect(parseLengthToMeters(typed(text, length), 'm'), text).toBeNull()
    }
  })

  it('still separates a pair where the box takes one', () => {
    expect(parseCurveInput('6,3', 'm')).toEqual({ kind: 'pair', a: 6, b: 3 })
    expect(parseCurveInput('6,3', 'm', false)).toEqual({ kind: 'length', meters: 6.3 })
    expect(parseArrayInput('100%→12,5%', 'm')).toEqual({ kind: 'ramp', from: 1, to: 0.125 })
  })
})

describe('typing after a refused value', () => {
  it('replaces it with the next digit', () => {
    const kept = typed('0x', length)
    noteTypedAttempt()
    expect(typed('3', length, kept)).toBe('3')
  })

  it('appends again after the first digit, and after Backspace', () => {
    noteTypedAttempt()
    expect(typed('35', length, '0x')).toBe('35')
    noteTypedAttempt()
    const shorter = typeInto('3yd', 'Backspace', length)
    expect(shorter).toBe('3y')
    expect(typed('4', length, shorter)).toBe('3y4')
  })

  it('keeps the text before an attempt, and text that holds no number', () => {
    expect(typed('5', length, "3'")).toBe("3'5")
    noteTypedAttempt()
    expect(typed('5', length, '-')).toBe('-5')
  })

  it('does not carry over to a new entry', () => {
    noteTypedAttempt()
    expect(typed('05', length)).toBe('05')
  })
})

describe('a sign or decimal mark typed after a refused value', () => {
  const after = (refused: string, keys: string, edit = length): string => {
    noteTypedAttempt()
    return typed(keys, edit, refused)
  }
  const curve = (buf: string, key: string): string => {
    noteTypedAttempt()
    return editCurveBuffer(keptEntry(buf, key, editCurveBuffer), key)
  }

  it('starts over where appending it could never be read', () => {
    expect(after('0.5', '-0.3')).toBe('-0.3')
    expect(after('-3', '-2')).toBe('-2')
    expect(after('3 1/', '-2')).toBe('-2')
    expect(after('3"', '-2')).toBe('-2')
    expect(after('3 1/', '.5')).toBe('.5')
    expect(after('3 1/', ',5')).toBe(',5')
    expect(after('0.5', '.7')).toBe('.7')
    expect(after('0.5', ',7')).toBe(',7')
    expect(after('2,5', '.7')).toBe('.7')
    expect(after('0.5', '-3', (b, k) => editShapeBuffer(b, k, 'm'))).toBe('-3')
    expect(curve('2.5', '.')).toBe('.')
    noteTypedAttempt()
    expect(keptEntry('2.5', ',')).toBe('')
  })

  it('appends wherever the longer text can still be read', () => {
    expect(after("5'", '-3')).toBe("5'3")
    expect(after("5' ", '-3')).toBe("5' 3")
    expect(after("5'6", '-1/2')).toBe("5'6-1/2")
    expect(after('3 ', '-1/2')).toBe('3 1/2')
    expect(after('3', ',4')).toBe('3,4')
    expect(after('3', '.5')).toBe('3.5')
    expect(after("5'3", '.5')).toBe("5'3.5")
    expect(after('30', '-', editNumericBuffer)).toBe('-30')
    expect(after('-30', '-', editNumericBuffer)).toBe('30')
    expect(curve('6', ',')).toBe('6,')
    expect(curve('2.5', ',')).toBe('2.5,')
    expect(curve('6,', '-')).toBe('6,-')
    expect(curve('100%', '-')).toBe('100%-')
    noteTypedAttempt()
    expect(typed('-4', editCurveBuffer, '3,')).toBe('3,-4')
    noteTypedAttempt()
    expect(typeDims('3.5', ',')).toBe('3.5,')
    noteTypedAttempt()
    expect(typeDims('3,4', '.')).toBe('3,4.')
  })

  it('appends where the box cannot open with that key, as in an array count', () => {
    expect(after('x0', ',', editArrayBuffer)).toBe('x0,')
    expect(after('x0', '.', editArrayBuffer)).toBe('x0.')
  })

  it('appends before any attempt', () => {
    expect(typed('-', length, '0.5')).toBe('0.5-')
    expect(typed('.', length, '0.5')).toBe('0.5.')
  })
})
