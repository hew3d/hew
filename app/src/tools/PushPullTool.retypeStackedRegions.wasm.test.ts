/**
 * Retyping a region pull must redo it on the drawing that was clicked, with
 * another drawing lying less than a metre above it. Today the re-pick casts
 * its ray from 1 m off the plane and takes whichever region it meets first.
 * Real compiled wasm module.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { PushPullTool } from './PushPullTool'
import type { Ray } from '../viewport/math'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import { getLengthUnit, setLengthUnit } from '../settings/units'

const __dirname = fileURLToPath(new URL('.', import.meta.url))
const prevUnit = getLengthUnit()

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
  setLengthUnit('mm')
})
afterAll(() => setLengthUnit(prevUnit))

/** A closed square [lo,hi]^2 at height z, on its own sketch. */
function square(scene: Scene, lo: number, hi: number, z: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, z, 0, 0, 1)
  const c: Array<[number, number]> = [[lo, lo], [hi, lo], [hi, hi], [lo, hi]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], z, b[0], b[1], z)
  }
  return sketch
}

const on = (x: number, y: number, z: number): Snap => ({ x, y, z, kind: 'face' })
const IDENTITY = Float64Array.of(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0)

describe('retyping a region pull with another drawing above it', () => {
  it('redoes the pull on the drawing that was clicked', () => {
    const scene = new Scene()
    square(scene, 0, 1, 0)
    const upper = square(scene, -0.2, 1.2, 0.5)
    const onToast = vi.fn()
    const onCommit = vi.fn()
    const tool = new PushPullTool(scene as unknown as WasmScene, new THREE.Group(), onCommit, onToast)

    // Seen from the side, below the upper drawing: only the lower one is hit.
    const click: Ray = { origin: [2, 0.5, 0.3], direction: [-1.5, 0, -0.3] }
    tool.onPointerMove(on(0.5, 0.5, 0), click)
    tool.onPointerDown(on(0.5, 0.5, 0), click)
    const up: Ray = { origin: [5.5, 0.5, 0.2], direction: [-1, 0, 0] }
    tool.onPointerMove(on(0.5, 0.5, 0.2), up)
    tool.onPointerDown(on(0.5, 0.5, 0.2), up)

    const bounds = (): number[] => {
      const ids = scene.object_ids()
      expect(ids.length).toBe(1)
      return Array.from(scene.object_bounds(ids[0], IDENTITY))
    }
    // Sanity: the first pull took the lower drawing.
    expect(bounds()[2]).toBeCloseTo(0, 6)
    expect(bounds()[5]).toBeCloseTo(0.2, 6)

    for (const key of ['3', '0', '0', 'Enter']) tool.onKey({ key } as KeyboardEvent)

    expect(onToast).not.toHaveBeenCalled()
    const b = bounds()
    expect(b[2]).toBeCloseTo(0, 6) // starts on the lower drawing's plane
    expect(b[5]).toBeCloseTo(0.3, 6)
    expect(b[0]).toBeCloseTo(0, 6) // the lower square's footprint
    expect(Array.from(scene.sketch_regions(upper)).length).toBe(1)
  })
})
