/**
 * Retyping a revolve's angle must redo it on the drawing that was picked,
 * with another drawing lying just above it. Today the profile is found again
 * by a ray from 25 cm off the plane, which meets the upper drawing first.
 * Real compiled wasm module.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { RevolveTool } from './RevolveTool'
import type { Ray } from '../viewport/math'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

function rect(scene: Scene, x0: number, x1: number, y0: number, y1: number, z: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, z, 0, 0, 1)
  const c: Array<[number, number]> = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], z, b[0], b[1], z)
  }
  return sketch
}

const point = (x: number, y: number, z: number): Snap => ({ x, y, z, kind: 'endpoint' })
const IDENTITY = Float64Array.of(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0)

describe('retyping a revolve with another drawing above the profile', () => {
  it('redoes the revolve on the drawing that was picked', () => {
    const scene = new Scene()
    rect(scene, 1, 2, 0, 1, 0)
    rect(scene, 0.8, 2.2, -0.2, 1.2, 0.1)
    const onToast = vi.fn()
    const onCommit = vi.fn()
    const tool = new RevolveTool(scene as unknown as WasmScene, new THREE.Group(), onCommit, onToast)

    // Seen from the side, below the upper drawing: only the lower one is hit.
    const click: Ray = { origin: [2.5, 0.5, 0.06], direction: [-1, 0, -0.06] }
    tool.onPointerMove(null, click)
    tool.onPointerDown(null, click)
    // Axis: the ground's Y axis.
    tool.onPointerDown(point(0, 0, 0), click)
    tool.onPointerDown(point(0, 1, 0), click)
    for (const key of ['9', '0', 'Enter']) tool.onKey({ key } as KeyboardEvent)
    expect(onToast).not.toHaveBeenCalled()
    expect(onCommit).toHaveBeenCalledTimes(1)

    for (const key of ['1', '8', '0', 'Enter']) tool.onKey({ key } as KeyboardEvent)

    expect(onToast).not.toHaveBeenCalled()
    const ids = scene.object_ids()
    expect(ids.length).toBe(1)
    const b = Array.from(scene.object_bounds(ids[0], IDENTITY))
    // A half turn of x in [1, 2] about Y reaches x in [-2, 2].
    expect(b[0]).toBeCloseTo(-2, 3)
    expect(b[3]).toBeCloseTo(2, 3)
  })
})
