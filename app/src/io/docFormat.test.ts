import { describe, expect, it } from 'vitest'
import {
  saveFormatForPath,
  SAVE_FORMAT_CHOICES,
  SKP_VERSION_FORMATS,
  NEWEST_SKP_VERSION,
  applyCompat,
  extensionFor,
  formatDescription,
  isSkpFormat,
  nameForFormat,
  normalizeDocFormat,
  skpTarget,
  skpVersionLabel,
  versionFor,
  stripKnownExtension,
} from './docFormat'

describe('stripKnownExtension', () => {
  it('removes one trailing known extension, case-insensitively', () => {
    expect(stripKnownExtension('Model.skp')).toBe('Model')
    expect(stripKnownExtension('Model.SKP')).toBe('Model')
    expect(stripKnownExtension('Chair.hew')).toBe('Chair')
    expect(stripKnownExtension('Kitchen.dae')).toBe('Kitchen')
    expect(stripKnownExtension('Part.stl')).toBe('Part')
    expect(stripKnownExtension('Scan.glb')).toBe('Scan')
    expect(stripKnownExtension('Scan.gltf')).toBe('Scan')
  })

  it('leaves other names alone and only strips the last extension', () => {
    expect(stripKnownExtension('Untitled')).toBe('Untitled')
    expect(stripKnownExtension('notes.txt')).toBe('notes.txt')
    expect(stripKnownExtension('Model.skp.hew')).toBe('Model.skp')
    expect(stripKnownExtension('v1.2 plan')).toBe('v1.2 plan')
  })
})

describe('nameForFormat', () => {
  it('swaps the extension instead of stacking (Model.skp -> Model.hew)', () => {
    expect(nameForFormat('Model.skp', 'hew')).toBe('Model.hew')
    expect(nameForFormat('Model.hew', 'skp2026')).toBe('Model.skp')
    expect(nameForFormat('Model', 'skp2017')).toBe('Model.skp')
    expect(nameForFormat('Model.skp', 'skp')).toBe('Model.skp')
  })
})

describe('the version table', () => {
  it('is the 21 public versions, newest first: 2027 to 2013, then 8 to 3', () => {
    expect(SKP_VERSION_FORMATS).toHaveLength(21)
    expect(SKP_VERSION_FORMATS.slice(0, 3)).toEqual(['skp2027', 'skp2026', 'skp2025'])
    expect(SKP_VERSION_FORMATS.slice(7, 9)).toEqual(['skp2020', 'skp2019'])
    expect(SKP_VERSION_FORMATS.slice(14)).toEqual(['skp2013', 'skp8', 'skp7', 'skp6', 'skp5', 'skp4', 'skp3'])
    expect(NEWEST_SKP_VERSION).toBe('skp2027')
    expect(skpVersionLabel('skp2023')).toBe('2023')
    expect(skpVersionLabel('skp8')).toBe('8')
  })

  it('preselects the document\'s own version, else the newest', () => {
    expect(versionFor('skp2023')).toBe('skp2023')
    expect(versionFor('skp8')).toBe('skp8')
    expect(versionFor('skp')).toBe('skp2027')
    expect(versionFor('hew')).toBe('skp2027')
    expect(versionFor(undefined)).toBe('skp2027')
  })
})

describe('format helpers', () => {
  it('knows which formats are SketchUp', () => {
    expect(isSkpFormat('hew')).toBe(false)
    expect(isSkpFormat('skp')).toBe(true)
    expect(isSkpFormat('skp2026')).toBe(true)
    expect(isSkpFormat('skp2017')).toBe(true)
  })

  it('maps formats to extensions, targets and descriptions', () => {
    expect(extensionFor('hew')).toBe('.hew')
    expect(extensionFor('skp2017')).toBe('.skp')
    expect(extensionFor('skp')).toBe('.skp')
    for (const f of SKP_VERSION_FORMATS) expect(skpTarget(f)).toBe(f)
    expect(skpTarget('skp')).toBe('skp')
    expect(skpTarget('hew')).toBe('skp2027')
    expect(formatDescription('hew')).toBe('Hew model')
    expect(formatDescription('skp')).toBe('SketchUp model')
    expect(formatDescription('skp2026')).toBe('SketchUp 2026 model')
    expect(formatDescription('skp2017')).toBe('SketchUp 2017 model')
    expect(formatDescription('skp8')).toBe('SketchUp 8 model')
  })

  it('normalizes unknown values to hew and accepts skp and every version', () => {
    expect(normalizeDocFormat(undefined)).toBe('hew')
    expect(normalizeDocFormat('')).toBe('hew')
    expect(normalizeDocFormat('skp')).toBe('skp')
    // An old record's 'skp2026' now reads as the year 2026.
    expect(normalizeDocFormat('skp2026')).toBe('skp2026')
    for (const f of SKP_VERSION_FORMATS) expect(normalizeDocFormat(f)).toBe(f)
    expect(normalizeDocFormat('skp2028')).toBe('hew')
    expect(normalizeDocFormat('skp2030')).toBe('hew')
    expect(normalizeDocFormat('skp9')).toBe('hew')
    expect(normalizeDocFormat('skp14')).toBe('hew')
    expect(normalizeDocFormat('skp21')).toBe('hew')
    expect(normalizeDocFormat('skp2012')).toBe('hew')
  })

  it('offers the Save As choices: Hew and one SketchUp entry', () => {
    expect(SAVE_FORMAT_CHOICES.map((c) => c.format)).toEqual(['hew', 'skp'])
    const skp = SAVE_FORMAT_CHOICES.find((c) => c.format === 'skp')
    expect(skp?.label).toBe('SketchUp (.skp)')
    expect(skp?.hint).toBe('Opens in the SketchUp version you pick and later.')
  })
})

describe('applyCompat', () => {
  it('turns by-content skp plus compat into skp2026 and leaves everything else alone', () => {
    expect(applyCompat('skp', true)).toBe('skp2026')
    expect(applyCompat('skp', false)).toBe('skp')
    expect(applyCompat('skp2023', true)).toBe('skp2023')
    expect(applyCompat('skp2027', true)).toBe('skp2027')
    expect(applyCompat('skp2017', true)).toBe('skp2017')
    expect(applyCompat('hew', true)).toBe('hew')
  })
})

describe('saveFormatForPath (the live API\'s hew.doc.save)', () => {
  it('follows the extension, keeping a SketchUp document\'s own format', () => {
    expect(saveFormatForPath('/m/a.hew', undefined, 'skp2017')).toBe('hew')
    expect(saveFormatForPath('/m/a.SKP', undefined, 'skp2017')).toBe('skp2017')
    expect(saveFormatForPath('/m/a.skp', undefined, 'skp2023')).toBe('skp2023')
    expect(saveFormatForPath('/m/a.skp', undefined, 'skp')).toBe('skp')
    // Not a SketchUp document: by content.
    expect(saveFormatForPath('/m/a.skp', undefined, 'hew')).toBe('skp')
    expect(saveFormatForPath('/m/a.skp', undefined, undefined)).toBe('skp')
  })

  it('takes a named format the extension agrees with, and refuses one it contradicts', () => {
    expect(saveFormatForPath('/m/a.skp', 'skp2017', 'hew')).toBe('skp2017')
    expect(saveFormatForPath('/m/a.skp', 'skp2023', 'skp2017')).toBe('skp2023')
    expect(saveFormatForPath('/m/a.skp', 'skp2027', 'hew')).toBe('skp2027')
    // Bare skp is by content, even on a document opened as a version.
    expect(saveFormatForPath('/m/a.skp', 'skp', 'skp2017')).toBe('skp')
    expect(saveFormatForPath('/m/a.skp', 'skp8', 'hew')).toBe('skp8')
    expect(saveFormatForPath('/m/a.skp', undefined, 'skp3')).toBe('skp3')
    expect(saveFormatForPath('/m/a.hew', 'skp2013', undefined)).toBeNull()
    expect(saveFormatForPath('/m/a.hew', 'skp2022', undefined)).toBeNull()
    expect(saveFormatForPath('/m/a.skp', 'skp21', undefined)).toBeNull()
    expect(saveFormatForPath('/m/a.skp', 'skp14', undefined)).toBeNull()
    expect(saveFormatForPath('/m/a.skp', 'skp2028', undefined)).toBeNull()
    expect(saveFormatForPath('/m/a.hew', 'hew', 'skp2026')).toBe('hew')
    expect(saveFormatForPath('/m/a.skp', 'hew', undefined)).toBeNull()
    expect(saveFormatForPath('/m/a.hew', 'skp', undefined)).toBeNull()
    expect(saveFormatForPath('/m/a.hew', 'obj', undefined)).toBeNull()
  })
})
