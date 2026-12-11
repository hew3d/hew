/**
 * Contract of `classifyDroppedFile` / `firstDroppableIndex` (io/dropRouting.ts):
 * what a file dropped on the window is for, decided by its extension alone and
 * without regard to case. Package P7 (top30 #24: A2-66, IO2-03, A4-20).
 */
import { describe, expect, it } from 'vitest'
import { classifyDroppedFile, firstDroppableIndex } from './dropRouting'

describe('classifyDroppedFile', () => {
  it.each(['model.hew', 'MODEL.HEW', 'Model.Hew', 'a.b.hEw'])('%s opens as a Hew document', (name) => {
    expect(classifyDroppedFile(name)).toBe('open')
  })

  it.each(['house.skp', 'HOUSE.SKP', 'House.Skp'])('%s is a SketchUp file', (name) => {
    expect(classifyDroppedFile(name)).toBe('import-skp')
  })

  it.each(['cube.stl', 'CUBE.STL', 'box.dae', 'BOX.DAE', 'thing.glb', 'THING.GLB', 'scene.gltf', 'Scene.GlTf'])(
    '%s imports as a model',
    (name) => {
      expect(classifyDroppedFile(name)).toBe('import-model')
    },
  )

  it.each(['plan.png', 'PLAN.PNG', 'photo.jpg', 'photo.JPEG', 'photo.jpeg'])('%s is a picture to place', (name) => {
    expect(classifyDroppedFile(name)).toBe('image')
  })

  it.each(['photo.xyz', 'model.obj', 'notes.txt', 'noextension', '.hewx', 'model.hew.txt', 'archive.hewx', 'hew', ''])(
    '%j is unsupported',
    (name) => {
      expect(classifyDroppedFile(name)).toBe('unsupported')
    },
  )

  it('reads the extension of a full path (desktop drops carry paths) with either separator', () => {
    expect(classifyDroppedFile('/home/k/models/Cube.STL')).toBe('import-model')
    expect(classifyDroppedFile('C:\\Users\\k\\MODEL.HEW')).toBe('open')
  })
})

describe('firstDroppableIndex', () => {
  it('skips an unsupported first file and picks the first one Hew can use', () => {
    expect(firstDroppableIndex(['photo.xyz', 'model.hew'])).toBe(1)
  })
  it('picks the first file when it is usable', () => {
    expect(firstDroppableIndex(['a.stl', 'b.hew'])).toBe(0)
  })
  it('is -1 when nothing is usable, and for an empty drop', () => {
    expect(firstDroppableIndex(['a.xyz', 'b.txt'])).toBe(-1)
    expect(firstDroppableIndex([])).toBe(-1)
  })
})

// Track B, D19: the desktop drop uses the same rule as the web drop.
describe('firstDroppablePath (desktop drop order)', () => {
  it('picks the first droppable path in drop order, not the first model anywhere', async () => {
    const mod = await import('./dropRouting')
    const pick = (mod as unknown as { firstDroppablePath?: (p: readonly string[]) => string | undefined }).firstDroppablePath
    expect(typeof pick, 'dropRouting exports firstDroppablePath(paths)').toBe('function')
    expect(pick?.(['/home/a/photo.png', '/home/a/a.stl'])).toBe('/home/a/photo.png')
    expect(pick?.(['C:\\x\\notes.txt', 'C:\\x\\a.hew', 'C:\\x\\b.hew'])).toBe('C:\\x\\a.hew')
    expect(pick?.(['/x/readme.txt'])).toBeUndefined()
  })
})
