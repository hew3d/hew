/**
 * A value typed during a gesture and then committed by a click: the box keeps
 * showing it while the pointer is off the plane, and the click uses it.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { ArcTool } from './ArcTool'
import { PolygonTool } from './PolygonTool'
import { RectangleTool } from './RectangleTool'
import type { Scene as WasmScene } from '../wasm/loader'
import { getLengthUnit, setLengthUnit } from '../settings/units'
import { click, down, on } from './staleGesture.kit'

const prevUnit = getLengthUnit()
beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
  setLengthUnit('m')
})
afterAll(() => setLengthUnit(prevUnit))

const type = (tool: { onKey(ev: KeyboardEvent): void }, text: string) => {
  for (const key of text) tool.onKey({ key } as KeyboardEvent)
}

describe('Rectangle typed size with the pointer above the horizon', () => {
  it.each(['ground', 'face'])('keeps the box showing it (%s)', (mode) => {
    const scene = new Scene()
    if (mode === 'face') {
      const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
      const c = [[0, 0], [1, 0], [1, 1], [0, 1]]
      c.forEach((a, i) => {
        const b = c[(i + 1) % 4]
        scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
      })
      scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
    }
    const shown = vi.fn()
    const tool = new RectangleTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), shown)
    if (mode === 'face') click(tool, 0.2, 0.2)
    else {
      tool.onPointerDown(on(0, 0, 0, 'ground'), down(0, 0))
    }
    type(tool, '2,3')
    tool.onPointerMove(null, { origin: [0, 0, 5], direction: [0, 1, 0.5] })
    expect(String(shown.mock.calls.at(-1)?.[0])).toContain('2 m × 3 m')
  })
})

describe('Polygon side count typed before the radius click', () => {
  it('draws with the typed count', () => {
    const scene = new Scene()
    const sides = vi.fn()
    const tool = new PolygonTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn(), sides)
    tool.onPointerDown(on(0, 0, 0, 'ground'), down(0, 0))
    tool.onPointerMove(on(1, 0, 0, 'ground'), down(1, 0))
    type(tool, '8s')
    tool.onPointerDown(on(1, 0, 0, 'ground'), down(1, 0))
    expect(sides).toHaveBeenCalledWith(8)
  })
})

describe('Arc typed value committed by a click', () => {
  it('places the chord end and the bulge at the typed sizes', () => {
    const scene = new Scene()
    const tool = new ArcTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn())
    const at = (x: number, y: number) => {
      tool.onPointerMove(on(x, y, 0, 'ground'), down(x, y))
      tool.onPointerDown(on(x, y, 0, 'ground'), down(x, y))
    }
    const stage = () => (tool as unknown as { planeStage: { kind: string; b?: number[] } }).planeStage
    at(0, 0)
    tool.onPointerMove(on(1, 0, 0, 'ground'), down(1, 0))
    type(tool, '4')
    tool.onPointerDown(on(1, 0, 0, 'ground'), down(1, 0))
    expect(stage().b?.[0]).toBeCloseTo(4, 6)

    const commit = vi.spyOn(scene, 'draft_end')
    tool.onPointerMove(on(2, 0.3, 0, 'ground'), down(2, 0.3))
    type(tool, '1')
    tool.onPointerDown(on(2, 0.3, 0, 'ground'), down(2, 0.3))
    expect(commit).toHaveBeenCalled()
    const spec = (tool as unknown as { retype: { spec: { s: number } } }).retype.spec
    expect(Math.abs(spec.s)).toBeCloseTo(1, 6)
  })
})
