/**
 * OffsetTool: a typed minus is honored. It used to be discarded, so the
 * positive distance committed on the side the minus asked to leave.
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

describe('OffsetTool: a typed negative distance', () => {
  it('after an outward drag on a face, -0.1 offsets inward', () => {
    const scene = new Scene()
    makeBox(scene)
    const { tool, onToast, type, distances } = harness(scene)
    tool.onPointerDown(null, down(0.5, 0.5))
    tool.onPointerMove(null, down(0.5, -0.2))
    type('-0.1')
    tool.onKey(key('Enter'))

    expect(onToast).not.toHaveBeenCalled()
    expect(distances()).toHaveLength(1)
    expect(distances()[0]).toBeCloseTo(-0.1, 9)
  })

  it('on a ground profile with no drag yet, -0.1 offsets inward', () => {
    const scene = new Scene()
    square(scene, 0, 1, 0)
    const { tool, onToast, type, distances } = harness(scene)
    tool.onPointerDown(null, down(0.5, 0.5))
    type('-0.1')
    tool.onKey(key('Enter'))

    expect(onToast).not.toHaveBeenCalled()
    expect(distances()).toHaveLength(1)
    expect(distances()[0]).toBeCloseTo(-0.1, 9)
  })
})
