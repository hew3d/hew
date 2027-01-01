/**
 * The reading rule and the class of a typed buffer, per box kind and decimal
 * mark. Buffers here are canonical, as the key translation leaves them: in the
 * Comma setting a typed "," is "." and a typed ";" is ","; in the Period
 * setting a typed ";" is ",".
 */
import { describe, expect, it } from 'vitest'
import type { DecimalMark } from '../settings/decimalMark'
import type { LengthFormat } from '../settings/units'
import { classifyEntry, splitEntry, type EntryBox, type EntryClass } from './typedEntry'

describe('splitEntry', () => {
  it.each<[EntryBox, DecimalMark, string, string[] | null]>([
    ['length', '.', '2.5', ['2.5']],
    ['length', '.', '2,5', ['2.5']],
    ['length', '.', '1,000', ['1.000']],
    ['length', '.', '1,000.5', null],
    ['length', '.', '1,000,000', null],
    ['length', ',', '2.5', ['2.5']],
    ['length', ',', '2,5', null], // typed "2;5"
    ['angle', '.', '30,5', ['30.5']],

    ['rectangle', '.', '3', ['3']],
    ['rectangle', '.', '3,4', ['3', '4']],
    ['rectangle', '.', '3x4', ['3', '4']],
    ['rectangle', '.', '3X4', ['3', '4']],
    ['rectangle', '.', '3 x 4', ['3', '4']],
    ['rectangle', '.', '3 4', ['3', '4']],
    ['rectangle', '.', '1cm 2cm', ['1cm', '2cm']],
    ['rectangle', '.', '1 cm', ['1 cm']], // a space inside one length
    ['rectangle', '.', '3 1/2', ['3 1/2']],
    ['rectangle', '.', "5' 3\"", ["5' 3\""]],
    ['rectangle', '.', '1,000', ['1', '000']],
    ['rectangle', '.', '1,000.5', ['1', '000.5']],
    ['rectangle', '.', '3,', ['3', '']],
    ['rectangle', '.', '2,5x3', null],
    ['rectangle', '.', '1,2,3', null],
    ['rectangle', ',', '3,4', ['3', '4']],
    ['rectangle', ',', '2.5x3', ['2.5', '3']],
    ['rectangle', ',', '3 4', ['3', '4']],
    ['rectangle', ',', '1.000', ['1.000']],
    ['rectangle', ',', '1,2,3', null],

    ['scaleEdge', '.', '2,3', ['2', '3']],
    ['scaleEdge', ',', '2,3', ['2', '3']],
    ['scaleEdge', ',', '2.3', ['2.3']],
    ['scaleEdge', '.', '1,2,3', null],

    ['scaleFace', '.', '2,5', ['2.5']],
    ['scaleFace', '.', '1,2,3', null],
    ['scaleFace', ',', '2,3', null],

    ['scaleCorner', '.', '2,3', ['2.3']],
    ['scaleCorner', '.', '1,2,3', ['1', '2', '3']],
    ['scaleCorner', '.', '1,000,000', ['1', '000', '000']],
    ['scaleCorner', '.', '1,2,3,4', null],
    ['scaleCorner', ',', '1,2,3', ['1', '2', '3']],
    ['scaleCorner', ',', '2,3', null],

    ['chamfer', '.', '2,5', ['2', '5']],
    ['chamfer', '.', '2.5,30deg', ['2.5', '30deg']],
    ['chamfer', '.', '2,5,30deg', null],
    ['chamfer', ',', '2.5', ['2.5']],
    ['chamfer', ',', '2.5,30deg', ['2.5', '30deg']],

    ['filletRound', '.', '2,5', ['2.5']],
    ['filletRound', ',', '2,5', null],
  ])('%s in %s reads "%s"', (box, mark, buf, want) => {
    expect(splitEntry(buf, box, mark, 'm')).toEqual(want)
  })

  // The array grammar joins two tokens with its own comma; the rule leaves it.
  it.each<[DecimalMark]>([['.'], [',']])('does not split an array entry in %s', (mark) => {
    expect(splitEntry('4x,3x', 'array', mark, 'm')).toEqual(['4x,3x'])
  })
})

type Row = [EntryBox, string, EntryClass]

const check = (mark: DecimalMark, rows: Row[], format: LengthFormat = 'm') => {
  it.each(rows)('%s "%s" is %s', (box, buf, want) => {
    expect(classifyEntry(buf, box, mark, format)).toBe(want)
  })
}

const readable = (box: EntryBox, ...bufs: string[]): Row[] => bufs.map((b) => [box, b, 'readable'])
const unfinished = (box: EntryBox, ...bufs: string[]): Row[] => bufs.map((b) => [box, b, 'unfinished'])
const invalid = (box: EntryBox, ...bufs: string[]): Row[] => bufs.map((b) => [box, b, 'invalid'])

describe('classifyEntry, Period setting', () => {
  check('.', [
    ...readable('length', '2', '2.5', '2,5', '2.', '2,', '.5', ',5', '-3', '0', '1,000', '1.000', '1/2', '3 1/2', '6-3/4', '10cm', '10 mm', '2m', '1ft'),
    ...unfinished('length', '-', '.', ',', '-.', '1/', '1/0', '3 1/', '6-', '24-', '10c', '10k', '1f', '1i'),
    ...invalid('length', '1,000.5', '1.000,5', '1.2.3', '1,000,000', '2,,', 'abc', '3yd', '48s'),

    ...readable('angle', '30', '30,5', '30.5°', '45deg', '45 deg', '45degree', '45degrees'),
    ...unfinished('angle', '-', '45d', '45 d', '45de', '45degr', '45degre'),
    ...invalid('angle', '30°5', '1,000.5', '45m'),

    ...readable('polygon', '8', '8s', '2,5', '2m'),
    ...unfinished('polygon', '-', '1/'),
    ...invalid('polygon', '8s2', '1,000.5'),

    ...readable('shape', '90', '90°', '90d', '90deg', '60%', '24s', '12,5%'),
    ...unfinished('shape', '-', '45de'),
    ...invalid('shape', '30°5', '60%5', '24s1', '1,000.5', '1,000,000', '1.2.3'),

    ...readable('lengthOrShape', '2', '2m', '30°', '60%', '24s'),
    ...invalid('lengthOrShape', '30°5', '1,000.5'),

    ...readable('rectangle', '3', '3,4', '3x4', '3 x 4', '3 4', '2.5,3', '1,000', '1,000.5', '1.000,5', '1cm,100mm', '3 1/2', '1 cm', '-3', '0'),
    ...unfinished('rectangle', '-', '.', '3,', '3x', '3 x ', '2.5,', '3,-', '3,4/', '10c'),
    ...invalid('rectangle', '1,2,3', '2,5x3', '1,000,000', '3x4x', '1.2.3'),

    ...readable('scaleEdge', '2', '2,3', '2.5', '24cm,24cm', '1,000', '1,000.5', '2x', '-2'),
    ...unfinished('scaleEdge', '-', '2,', '2,-', '24cm,'),
    ...invalid('scaleEdge', '1,2,3', '1.2.3', '1,000,000'),

    ...readable('scaleFace', '2', '2,3', '2,5', '1,000', '2x'),
    ...unfinished('scaleFace', '-', '.'),
    ...invalid('scaleFace', '1,2,3', '1,000.5', '1.2.3'),

    ...readable('scaleCorner', '2', '2,3', '2,5', '1,2,3', '1,000,000'),
    ...unfinished('scaleCorner', '-', '1,2,', '24cm,24cm', '1,000.5'),
    ...invalid('scaleCorner', '1,2,3,', '1,2,3,4', '1.2.3'),

    ...readable('chamfer', '6', '2,5', '6,45', '6,45deg', '6,45°', '2.5,30deg', '1,000.5'),
    ...unfinished('chamfer', '-', '6,', '6,45d', '6,45de'),
    ...invalid('chamfer', '2,5,30deg', '1,2,3', '1,000,000'),

    ...readable('filletRound', '6', '2,5', '2.5', '8s', '2mm'),
    ...unfinished('filletRound', '-', '1/'),
    ...invalid('filletRound', '1,000.5', '1,2,3', '8s2'),

    ...readable('array', '4x', 'x4', '4/', '/4', '4x,3x', 'x4,x3', '4x,x3'),
    ...unfinished('array', 'x', '/', 'x0', '3', '4x,', '4x,x', '4x,3'),
    ...invalid('array', '4x,3x,', '4/,', '5x3'),

    ...readable('pathArray', '12', '12x', '100%->40%', '100%→40%'),
    ...unfinished('pathArray', '100%', '100%-', '100%→', '100%->4'),

    ...readable('positionTexture', '45', '45,5', '2x', '0,5x', '45deg', '45°'),
    ...unfinished('positionTexture', '-', '45d'),
    ...invalid('positionTexture', '2x3', '1,000.5'),

    ...readable('fov', '45', '45,5', '50mm', '50 mm', '45deg', '45°', '50 ', '0'),
    ...unfinished('fov', '50m', '45d', '45de'),
    ...invalid('fov', '50mmm', '1,000.5', 'abc'),
  ])

  describe('in feet and inches', () => {
    check('.', [
      ...readable('length', "5'", "5' 3", "5' 3/4", '5\'6"', "5',5"),
      ...unfinished('length', "5' 3/", '3 1/'),
      ...invalid('length', "5''", '3"5'),
      ...readable('rectangle', "5',23\"", "5' 3\""),
      ...unfinished('rectangle', "5',"),
    ], 'arch')
  })
})

describe('classifyEntry, Comma setting', () => {
  check(',', [
    ...readable('length', '2', '2.5', '2.', '.5', '1.000', '3 1/2'),
    ...unfinished('length', '-', '.', '1/'),
    // "2;5", and the buffers behind "1.000,5", "1,000,000" and "1.2.3".
    ...invalid('length', '2,', '2,5', '1.000.5', '1.000.000', '1.2.3'),

    ...readable('angle', '30.5'),
    ...invalid('angle', '30,5'),

    ...readable('rectangle', '3', '3.', '3.4', '3,4', '3x4', '3 4', '2.5x3', '1.000'),
    ...unfinished('rectangle', '3,', '3x'),
    ...invalid('rectangle', '1,2,3', '1.000.5', '1.000.000'),

    ...readable('scaleEdge', '2.3', '2,3'),
    ...unfinished('scaleEdge', '2,', '2,-'),
    ...invalid('scaleEdge', '1,2,3', '1.000.5'),

    ...readable('scaleFace', '2.3'),
    ...invalid('scaleFace', '2,', '2,3', '1,2,3'),

    ...readable('scaleCorner', '2.3', '1,2,3'),
    ...unfinished('scaleCorner', '1,', '1,2,', '2,3'),
    ...invalid('scaleCorner', '1,2,3,', '1,2,3,4', '2,3,4,', '1.000.000'),

    ...readable('chamfer', '2.5', '2,5', '2.5,30deg'),
    ...unfinished('chamfer', '2,', '2,30d'),
    ...invalid('chamfer', '2,5,', '2.5,3.0.', '1.000.5'),

    ...readable('filletRound', '2.5'),
    ...invalid('filletRound', '2,', '2,5'),

    // Typed "4x;3x" is the grid; typed "4x,3x" arrives as "4x.3x".
    ...readable('array', '4x', '4x,3x'),
    ...unfinished('array', '4x,'),
    ...invalid('array', '4x.3x'),

    ...readable('fov', '1.7', '50mm'),
    ...invalid('fov', '2,', '2,5'),
  ])
})

// Where the design's wording and its definition of "invalid" leave the class
// open, only what both agree on is pinned.
describe('classifyEntry, not pinned between unfinished and invalid', () => {
  it.each<[EntryBox, DecimalMark, string]>([
    ['rectangle', '.', ','], // a comma never opens a Rectangle entry
  ])('%s in %s does not read "%s"', (box, mark, buf) => {
    expect(classifyEntry(buf, box, mark, 'm')).not.toBe('readable')
  })

  it.each<[EntryBox, string]>([
    ['length', '1 '], // trims to a length that reads
    ['rectangle', '3 '],
  ])('%s does not call "%s" invalid', (box, buf) => {
    expect(classifyEntry(buf, box, '.', 'm')).not.toBe('invalid')
  })
})

describe('a chamfer box takes a facet count', () => {
  it.each(['.', ','] as const)('8s reads with mark %s', (mark) => {
    expect(classifyEntry('8s', 'chamfer', mark, 'm')).toBe('readable')
  })

  it('is not one half of a pair', () => {
    expect(classifyEntry('8s,3', 'chamfer', '.', 'm')).toBe('invalid')
  })
})
