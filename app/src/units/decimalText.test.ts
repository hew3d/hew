import { describe, expect, it } from 'vitest'
import type { DecimalMark } from '../settings/decimalMark'
import { displayBuffer, fieldText, valueListSeparator } from './decimalText'

describe('fieldText', () => {
  it.each<[DecimalMark, string, string | null]>([
    ['.', '2.5', '2.5'],
    ['.', '2,5', '2,5'],
    ['.', '2;5', '2,5'],
    ['.', '1;000;5', '1,000,5'],
    ['.', '', ''],
    ['.', "5' 3\"", "5' 3\""],
    [',', '2,5', '2.5'],
    [',', '2.5', '2.5'],
    [',', '2;5', null],
    [',', ';', null],
    [',', '1.000,5', '1.000.5'], // two marks: the parser refuses it
    [',', '50mm', '50mm'],
    [',', '', ''],
  ])('in %s turns "%s" into %s', (mark, text, want) => {
    expect(fieldText(text, mark)).toBe(want)
  })
})

describe('displayBuffer', () => {
  it.each<[DecimalMark, string, string]>([
    ['.', '2.5', '2.5'],
    ['.', '2,5', '2,5'], // a typed comma stays; a typed ";" already arrived as ","
    ['.', '1,2,3', '1,2,3'],
    [',', '2.5', '2,5'],
    [',', '2,5', '2;5'],
    [',', '1.5,2.5,3', '1,5;2,5;3'], // both maps at once, neither twice
    [',', '4x,3x', '4x;3x'],
    [',', '2.5cm', '2,5cm'],
    [',', '', ''],
  ])('in %s shows "%s" as "%s"', (mark, buf, want) => {
    expect(displayBuffer(buf, mark)).toBe(want)
  })
})

describe('valueListSeparator', () => {
  it('is a comma in the Period setting and a semicolon in the Comma setting', () => {
    expect(valueListSeparator('.')).toBe(',')
    expect(valueListSeparator(',')).toBe(';')
  })
})
