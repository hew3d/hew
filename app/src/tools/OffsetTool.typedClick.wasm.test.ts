/**
 * OffsetTool: a click while a distance is typed commits the typed distance,
 * as Enter does. The click used to commit the pointer distance and drop the
 * entry without a word.
 * Runs against the real compiled wasm kernel.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { OffsetTool } from './OffsetTool'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

/** A square sketch [x0,x1]x[x0,x1] on the horizontal plane at height z. */
function square(scene: Scene, x0: number, x1: number, z: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, z, 0, 0, 1)
  const c: Array<[number, number]> = [[x0, x0], [x1, x0], [x1, x1], [x0, x1]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], z, b[0], b[1], z)
  }
  return sketch
}

/** A 1x1x1 box standing on the ground at the origin. */
function makeBox(scene: Scene): bigint {
  const sketch = square(scene, 0, 1, 0)
  return scene.extrude_region(sketch, Array.from(scene.sketch_regions(sketch))[0], 1)
}

/** A ray from straight above (x, y) looking down. */
const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })
const key = (k: string) => ({ key: k, preventDefault: () => {} }) as KeyboardEvent

function harness(scene: Scene) {
  const onToast = vi.fn()
  const tool = new OffsetTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, vi.fn())
  const drafted = vi.spyOn(scene, 'draft_offset_region')
  const type = (text: string) => { for (const ch of text) tool.onKey(key(ch)) }
  const distances = () => drafted.mock.calls.map((c) => c[2])
  return { tool, onToast, type, distances }
}

describe('OffsetTool: a click commits the typed distance', () => {
  it('commits the typed 0.3 inward, not the 0.1 under the pointer', () => {
    const scene = new Scene()
    makeBox(scene)
    const { tool, onToast, type, distances } = harness(scene)
    tool.onPointerDown(null, down(0.5, 0.5))
    tool.onPointerMove(null, down(0.5, 0.1))
    type('0.3')
    tool.onPointerDown(null, down(0.5, 0.1))

    expect(onToast).not.toHaveBeenCalled()
    expect(distances()).toHaveLength(1)
    expect(distances()[0]).toBeCloseTo(-0.3, 9)
  })
})

describe('OffsetTool: a click with an unreadable distance typed', () => {
  it.each(['2,5,3', '1,000.5'])('leaves the box red and commits nothing for %s', (typed) => {
    const scene = new Scene()
    makeBox(scene)
    const onMeasurement = vi.fn()
    const tool = new OffsetTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), onMeasurement)
    const drafted = vi.spyOn(scene, 'draft_offset_region')
    tool.onPointerDown(null, down(0.5, 0.5))
    tool.onPointerMove(null, down(0.5, 0.1))
    for (const ch of typed) tool.onKey(key(ch))
    tool.onPointerDown(null, down(0.5, 0.1))

    expect(drafted).not.toHaveBeenCalled()
    expect(tool.capturingInput()).toBe(true)
    expect(onMeasurement.mock.calls.at(-1)?.[1]?.blocked).toEqual({
      code: 'TypedValueUnused',
      reason: `Can't read “${typed}”.`,
    })
  })
})
