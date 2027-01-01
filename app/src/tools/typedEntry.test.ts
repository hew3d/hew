import { describe, it, expect } from 'vitest'
import { editArrayBuffer, editDimsBuffer, editLengthBuffer, editNumericBuffer, parseDistance, parsePolygonSideCount, parseScaleOrRotate } from './moveInput'
import { parseDimensionsToMeters, parseLengthToMeters } from '../settings/units'
import {
  angleReadout, isEntryKey, isFovEntryKey, isNumericInputKey, isSymbolEntryKey, parseAngle, readTextureSize, refusalFor,
  typeDims, typeInto,
} from './typedEntry'

const length = (b: string, k: string) => editLengthBuffer(b, k, 'm')
const type = (text: string, edit: (b: string, k: string) => string) =>
  [...text].reduce((b, k) => typeInto(b, k, edit), '')

describe('typeInto — no keystroke is dropped on the way to the parser', () => {
  it.each(['2,5', '3yd', '1+1', '2.5.1', '48s', "5-'"])('keeps %s in a length buffer', (text) => {
    expect(type(text, length)).toBe(text)
  })

  it.each(['2,5x3,5', '-3,5', ',5', 'x3', '3,,4'])('keeps %s in a dimensions buffer', (text) => {
    expect([...text].reduce(typeDims, '')).toBe(text)
  })

  it('keeps the tail of a finished array token', () => {
    expect(type('5x3', editArrayBuffer)).toBe('5x3')
  })

  it.each(['q', 'x', '[', ';', '?', ' '])('does not start an entry with a stray %j', (stray) => {
    expect(type(`${stray}45`, length)).toBe(stray === ' ' ? ' 45' : '45')
    expect(type(`${stray}45`, editNumericBuffer)).toBe('45')
    expect(isEntryKey('', stray, () => false)).toBe(false)
  })

  it('keeps a stray character once an entry is under way', () => {
    expect(isEntryKey('3', 'q', () => false)).toBe(true)
    expect(isEntryKey('3', 'Shift', () => false)).toBe(false)
    expect(isSymbolEntryKey('3', ',')).toBe(true)
    expect(isSymbolEntryKey('3', 'q')).toBe(false)
    expect(isSymbolEntryKey('3', 'ь')).toBe(false)
    expect(isSymbolEntryKey('', ',')).toBe(false)
  })

  it.each([
    ["5'-6\"", 1.6764],
    ["5' - 6\"", 1.6764],
    ["5'-6 1/2\"", 1.6891],
  ])('reads the architectural hyphen in %s', (text, meters) => {
    expect(parseLengthToMeters(type(text, length), 'arch')).toBeCloseTo(meters, 6)
  })

  it('reads the architectural hyphen in a dimensions buffer, and keeps a sign', () => {
    const dims = parseDimensionsToMeters([..."5'-6\"x3'"].reduce(typeDims, ''))
    expect(dims?.[0]).toBeCloseTo(1.6764, 6)
    expect(dims?.[1]).toBeCloseTo(0.9144, 6)
    expect([...'3,-5'].reduce(typeDims, '')).toBe('3,-5')
  })

  it('drops a space the grammar ignores, so a side count or angle still reads', () => {
    expect(parsePolygonSideCount('8s ')).toBe(8)
    expect(type('45 ', editNumericBuffer)).toBe('45')
    expect(parseAngle('45 ')).toBe(45)
  })

  it('Backspace removes a kept key', () => {
    expect(typeInto(type('2,', length), 'Backspace', length)).toBe('2')
  })
})

describe('parseDistance and parseAngle read the whole buffer or nothing', () => {
  it.each(['2,5,3', '1+1', '3d', '1.2.3', '', '-'])('refuses %j', (text) => {
    expect(parseDistance(text)).toBeNull()
  })

  it('reads an angle with or without its degree mark', () => {
    expect(parseAngle('45')).toBe(45)
    expect(parseAngle(type('45°', editNumericBuffer))).toBe(45)
    expect(parseAngle(type('45deg', editNumericBuffer))).toBe(45)
    expect(angleReadout('45°')).toBe('45°')
    expect(angleReadout('45')).toBe('45°')
    expect(isNumericInputKey('7')).toBe(true)
  })

  it.each(['45degrees', '45 degrees', '45 degs', '45DEG'])('reads %j', (text) => {
    expect(parseAngle(text)).toBe(45)
  })

  it('reads a degree mark in Position Texture, as a rotation', () => {
    expect(parseScaleOrRotate('45°', 'scale')).toEqual({ mode: 'rotate', value: 45 })
    expect(parseScaleOrRotate('45 ', 'rotate')).toEqual({ mode: 'rotate', value: 45 })
  })
})

describe('refusals', () => {
  it('says nothing about an entry that holds no number', () => {
    expect(refusalFor('x')).toBeNull()
    expect(refusalFor('-')).toBeNull()
    expect(refusalFor('2,5')).toContain('2,5')
  })

  it('treats an empty texture size as missing, not unreadable', () => {
    expect(readTextureSize('', '1', 'm')).toEqual({ kind: 'notPositive' })
    expect(readTextureSize('1', '0', 'm')).toEqual({ kind: 'notPositive' })
    expect(readTextureSize('1+1', '', 'm')).toEqual({ kind: 'unreadable', value: '1+1' })
    expect(readTextureSize('600mm', '2', 'm')).toEqual({ kind: 'ok', width: 0.6, height: 2 })
  })
})

describe('the Field of View entry keys', () => {
  it('never takes a Cmd or Ctrl chord', () => {
    for (const key of [',', '/', '-', '=', '4', 'z']) expect(isFovEntryKey(true, key, true)).toBe(false)
  })

  it.each([';', "'", '"', ':', '+', '*', '%', '=', '(', ')', '_', '['])('keeps %j in an open entry', (key) => {
    expect(isFovEntryKey(true, key, false)).toBe(true)
    expect(isFovEntryKey(false, key, false)).toBe(false)
  })

  it('opens on a digit and then takes what would change the number', () => {
    expect(isFovEntryKey(false, '4', false)).toBe(true)
    expect(isFovEntryKey(false, ',', false)).toBe(true)
    expect(isFovEntryKey(true, ',', false)).toBe(true)
    expect(isFovEntryKey(true, 'Shift', false)).toBe(false)
    expect(isFovEntryKey(true, 'ArrowUp', false)).toBe(false)
  })
})
