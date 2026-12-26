// @vitest-environment jsdom
import { describe, expect, it } from 'vitest'
import { setLengthUnit, getLengthUnit } from '../settings/units'
import { keyForLockedGesture, shiftedEntryKey } from './shiftEntryKey'

describe('shiftedEntryKey', () => {
  it.each([
    ['@', 'Digit2', '2'], // US
    ['"', 'Digit2', '2'], // German, UK
    ['/', 'Digit7', '7'], // German
    ['*', 'Digit8', '8'],
    ['_', 'Minus', '-'], // US
    ['_', 'Slash', '-'], // German
    ['_', 'NumpadSubtract', '-'],
    ['>', 'Period', '.'], // US
    [':', 'Period', '.'], // German
    ['?', 'Slash', '/'], // US
    ['?', 'KeyM', ','], // French
    ['"', 'Quote', "'"], // US
    ['<', 'Comma', ','], // US
    [';', 'Comma', ','], // German
  ])('reads %s on %s as %s', (key, code, want) => {
    expect(shiftedEntryKey(key, code)).toBe(want)
  })

  it.each([
    ['2', 'Digit2'], // French digits are the shifted row
    ['5', 'Numpad5'],
    ['ArrowDown', 'Numpad2'], // NumLock off
    ['"', 'Backquote'],
    ["'", 'Backslash'],
    ['.', 'Comma'], // French
    ['x', 'KeyX'],
    ['Enter', 'Enter'],
  ])('leaves %s on %s alone', (key, code) => {
    expect(shiftedEntryKey(key, code)).toBeNull()
  })
})

describe('keyForLockedGesture and the marks a length needs', () => {
  const read = (key: string, code: string, unit: 'm' | 'arch', typed: string): string => {
    const before = getLengthUnit()
    setLengthUnit(unit)
    try {
      const ev = new KeyboardEvent('keydown', { key, code, shiftKey: true })
      return keyForLockedGesture(ev, { shiftLockEngaged: () => true, typedEntry: () => typed }).key
    } finally {
      setLengthUnit(before)
    }
  }

  it.each([['"', 'Digit2'], ['/', 'Digit7']])('keeps %s on %s after a digit of an imperial length', (key, code) => {
    expect(read(key, code, 'arch', '6')).toBe(key)
  })

  it('reads the US quote key as inches once feet are entered', () => {
    expect(read('"', 'Quote', 'arch', '5')).toBe("'")
    expect(read('"', 'Quote', 'arch', "5'6")).toBe('"')
  })

  it.each([['"', 'Digit2', '2'], ['/', 'Digit7', '7']])('reads %s on %s as a digit otherwise', (key, code, digit) => {
    expect(read(key, code, 'arch', '')).toBe(digit)
    expect(read(key, code, 'm', '6')).toBe(digit)
  })
})
