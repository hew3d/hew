// @vitest-environment jsdom
/** Field text is translated for the effective decimal mark; a tool's buffer is not. */
import { afterEach, describe, expect, it } from 'vitest'
import { setDecimalMarkSetting } from './decimalMark'
import { parseLengthToMeters, parseTypedLength } from './units'
import { readTextureSize } from '../tools/typedEntry'
import { parseSoftenDegrees } from '../panels/smoothActions'
import { parseSecondsInput } from '../scenes/scenesModel'
import { parseCustomScale } from '../print/scale'

afterEach(() => setDecimalMarkSetting('auto'))

describe('fields in the Comma setting', () => {
  it('read a comma or a period as the mark and refuse a semicolon', () => {
    setDecimalMarkSetting('comma')
    expect(parseLengthToMeters('2,5', 'm')).toBe(2.5)
    expect(parseLengthToMeters('2.5', 'm')).toBe(2.5)
    expect(parseLengthToMeters('2;5', 'm')).toBeNull()
    expect(readTextureSize('2;5', '1', 'm')).toEqual({ kind: 'unreadable', value: '2;5' })
    expect(parseSoftenDegrees('12,5')).toBe(12.5)
    expect(parseSoftenDegrees('12;5')).toBeNull()
    expect(parseSecondsInput('2,5')).toBe(2.5)
    expect(parseSecondsInput('2;5')).toBeUndefined()
    expect(parseCustomScale('1;0', '10', 'cm')).toBeNull()
  })
})

describe('fields in the Period setting', () => {
  it('read a semicolon as a comma, so 2;5 is 2.5', () => {
    setDecimalMarkSetting('period')
    expect(parseLengthToMeters('2;5', 'm')).toBe(2.5)
    expect(parseSoftenDegrees('12;5')).toBe(12.5)
    expect(parseSecondsInput('2;5')).toBe(2.5)
    expect(parseCustomScale('1;0', '10', 'cm')?.paperMeters).toBe(0.01)
  })

  it('leaves the typed-buffer entry untranslated', () => {
    setDecimalMarkSetting('period')
    expect(parseTypedLength('2;5', 'm')).toBeNull()
  })
})
