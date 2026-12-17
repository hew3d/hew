import { describe, expect, it, beforeEach } from 'vitest'
import { scalePresetsFor } from '../print/scale'
import {
  DEFAULT_STL_SEGMENTS,
  collapseDoubledExtension,
  EXPORT_FORMATS,
  STL_RESOLUTIONS,
  defaultSvgScaleIndex,
  exportChoiceFrom,
  exportPanelFormats,
  panelIdFor,
  saveFormatFrom,
  savePanelFormats,
} from './savePanel'
import { SKP_VERSION_FORMATS } from './docFormat'
import { requiresPreview } from '../test/requiresPreview'

describe('the native save panel\'s formats', () => {
  it('Save As lists Hew and one SketchUp entry with a Version list and no checkbox', () => {
    const formats = savePanelFormats()
    expect(formats.map((f) => [f.id, f.extension])).toEqual([
      ['hew', 'hew'],
      ['skp', 'skp'],
    ])
    expect(formats[1].label).toBe('SketchUp (.skp)')
    expect(formats[0].options).toEqual([])
    const options = formats[1].options ?? []
    expect(options).toHaveLength(1)
    const version = options[0]
    expect(version).toMatchObject({ kind: 'select', id: 'version', label: 'Version', value: 'skp2027' })
    expect(version.kind === 'select' && version.choices.map((c) => c.value)).toEqual([...SKP_VERSION_FORMATS])
    expect(version.kind === 'select' && version.choices[0]).toEqual({ value: 'skp2027', label: 'SketchUp 2027' })
    expect(version.kind === 'select' && version.choices.find((c) => c.value === 'skp8')?.label).toBe('SketchUp 8')
    // Preselected to the file's own version.
    expect(savePanelFormats('skp2013')[1].options?.[0]).toMatchObject({ value: 'skp2013' })
    expect(savePanelFormats('skp2023')[1].options?.[0]).toMatchObject({ value: 'skp2023' })
    expect(savePanelFormats('skp')[1].options?.[0]).toMatchObject({ value: 'skp2027' })
    expect(savePanelFormats('hew')[1].options?.[0]).toMatchObject({ value: 'skp2027' })
    expect(panelIdFor('skp2013')).toBe('skp')
    expect(panelIdFor('skp')).toBe('skp')
    expect(panelIdFor('hew')).toBe('hew')
  })

  it('reads the format Save As picked: always a version for SketchUp, never by content', () => {
    expect(saveFormatFrom({ path: '/a.skp', format: 'skp', options: { version: 'skp8' } })).toBe('skp8')
    expect(saveFormatFrom({ path: '/a.skp', format: 'skp', options: { version: 'skp2023' } })).toBe('skp2023')
    expect(saveFormatFrom({ path: '/a.skp', format: 'skp', options: {} })).toBe('skp2027')
    expect(saveFormatFrom({ path: '/a.skp', format: 'skp', options: { version: 'skp14' } })).toBe('skp2027')
    expect(saveFormatFrom({ path: '/a.hew', format: 'hew', options: {} })).toBe('hew')
    expect(saveFormatFrom({ path: '/a.hew', format: 'anything', options: {} })).toBe('hew')
  })

  it('Export lists every format the in-app dialog does, STL and SVG with their options', () => {
    const formats = exportPanelFormats('mm')
    expect(formats.map((f) => f.id)).toEqual(EXPORT_FORMATS.map((f) => f.format))
    expect(formats.map((f) => f.id)).toEqual(['glb', 'stl', '3mf', 'usdz', 'svg', 'skp'])
    expect(formats.find((f) => f.id === 'skp')?.label).toBe('SketchUp (.skp)')
    const skp = formats.find((f) => f.id === 'skp')?.options ?? []
    expect(skp).toHaveLength(1)
    expect(skp[0]).toMatchObject({ kind: 'select', id: 'version', label: 'Version', value: 'skp2027' })
    expect(exportPanelFormats('mm', 'skp2021').find((f) => f.id === 'skp')?.options?.[0]).toMatchObject({ value: 'skp2021' })
    const byId = Object.fromEntries(formats.map((f) => [f.id, f]))
    expect(byId.glb.options).toEqual([])
    const stl = byId.stl.options ?? []
    expect(stl).toHaveLength(1)
    expect(stl[0]).toMatchObject({ kind: 'select', id: 'segments', value: String(DEFAULT_STL_SEGMENTS) })
    expect(stl[0].kind === 'select' && stl[0].choices.map((c) => c.value)).toEqual(
      STL_RESOLUTIONS.map((r) => String(r.value)),
    )
    expect((byId.svg.options ?? []).map((o) => [o.kind, o.id])).toEqual([
      ['select', 'view'],
      ['select', 'scale'],
      ['check', 'hidden'],
      ['check', 'dimensions'],
    ])
  })
})

describe('Export cages instead', () => {
  beforeEach((ctx) => { requiresPreview(ctx, 'smooth') })
  it('adds the check to the mesh formats only when the model has a Smooth object', () => {
    const plain = Object.fromEntries(exportPanelFormats('mm').map((f) => [f.id, f.options ?? []]))
    expect(plain.glb).toEqual([])
    const smooth = Object.fromEntries(exportPanelFormats('mm', undefined, true).map((f) => [f.id, f.options ?? []]))
    for (const id of ['glb', 'stl', '3mf', 'usdz']) {
      expect(smooth[id].map((o) => [o.kind, o.id])).toContainEqual(['check', 'cages'])
    }
    expect(smooth.svg.map((o) => o.id)).not.toContain('cages')
    expect(smooth.skp.map((o) => o.id)).not.toContain('cages')
  })

  it('reads the choice back from the panel', () => {
    expect(exportChoiceFrom({ path: '/m.stl', format: 'stl', options: { segments: '48', cages: true } }, 'mm')?.cages).toBe(true)
    expect(exportChoiceFrom({ path: '/m.stl', format: 'stl', options: { segments: '48', cages: false } }, 'mm')?.cages).toBeUndefined()
    // A format with no cages ignores the flag.
    expect(exportChoiceFrom({ path: '/m.skp', format: 'skp', options: { cages: true } }, 'mm')?.cages).toBeUndefined()
  })
})

describe('an export from the panel\'s answer', () => {
  it('carries the STL resolution picked', () => {
    const choice = exportChoiceFrom({ path: '/m.stl', format: 'stl', options: { segments: '96' } }, 'mm')
    expect(choice).toEqual({ format: 'stl', stlSegmentsPerTurn: 96 })
  })

  it('carries the SketchUp version picked, 2027 when the answer has none', () => {
    expect(exportChoiceFrom({ path: '/m.skp', format: 'skp', options: { version: 'skp2017' } }, 'mm')).toMatchObject({
      format: 'skp',
      skpVersion: 'skp2017',
    })
    expect(exportChoiceFrom({ path: '/m.skp', format: 'skp', options: {} }, 'mm')?.skpVersion).toBe('skp2027')
    expect(exportChoiceFrom({ path: '/m.skp', format: 'skp', options: { version: 'skp21' } }, 'mm')?.skpVersion).toBe('skp2027')
    // A version is reached through the one entry, not by its own id.
    expect(exportChoiceFrom({ path: '/m.skp', format: 'skp2017', options: {} }, 'mm')).toBeNull()
  })

  it('carries the SVG view, scale and switches picked', () => {
    const presets = scalePresetsFor('mm')
    const choice = exportChoiceFrom(
      {
        path: '/m.svg',
        format: 'svg',
        options: { view: 'top', scale: '2', hidden: true, dimensions: false },
      },
      'mm',
    )
    expect(choice?.svg).toEqual({
      view: 'top',
      scale: presets[2],
      hiddenDashed: true,
      includeDimensions: false,
    })
  })

  it('falls back to the defaults for values it does not know, and refuses an unknown format', () => {
    const presets = scalePresetsFor('arch')
    const choice = exportChoiceFrom(
      { path: '/m.svg', format: 'svg', options: { view: 'sideways', scale: '999', segments: 'many' } },
      'arch',
    )
    expect(choice?.stlSegmentsPerTurn).toBe(DEFAULT_STL_SEGMENTS)
    expect(choice?.svg?.view).toBe('current')
    expect(choice?.svg?.scale).toEqual(presets[defaultSvgScaleIndex(presets)])
    expect(choice?.svg?.includeDimensions).toBe(true)
    expect(exportChoiceFrom({ path: '/m.obj', format: 'obj', options: {} }, 'mm')).toBeNull()
  })
})

describe('a doubled extension from the native panel', () => {
  it('is reduced to one, in any case, and nothing else is touched', () => {
    expect(collapseDoubledExtension('/d/kb10test.hew.hew', 'hew')).toBe('/d/kb10test.hew')
    expect(collapseDoubledExtension('/d/Model.HEW.hew', 'hew')).toBe('/d/Model.HEW')
    expect(collapseDoubledExtension('/d/Model.hew', 'hew')).toBe('/d/Model.hew')
    expect(collapseDoubledExtension('/d/Model', 'hew')).toBe('/d/Model')
    expect(collapseDoubledExtension('/d/Model.hew', 'skp')).toBe('/d/Model.hew')
    expect(collapseDoubledExtension('/d/a.stl.stl', 'stl')).toBe('/d/a.stl')
  })
})
