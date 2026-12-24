/**
 * OffsetTool: a drawn region standing in front of a solid's face takes the
 * click, as it does in Push/Pull. Offset used to act on the face behind.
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

/** A 1x1x1 box with a free square drawn 0.5 above its top. */
function boxUnderDrawing(scene: Scene): bigint {
  const box = makeBox(scene)
  square(scene, 0.25, 0.75, 1.5)
  return box
}

describe('OffsetTool: a drawn region in front of a face', () => {
  it('offsets the drawn region, not the face behind it', () => {
    const scene = new Scene()
    boxUnderDrawing(scene)
    const { tool, onToast } = harness(scene)
    tool.onPointerDown(null, down(0.5, 0.5))

    expect(onToast).not.toHaveBeenCalled()
    // The drag plane is the picked region's plane.
    expect(tool.snapConstraint()?.constraintPlane?.point[2]).toBeCloseTo(1.5, 9)
  })

  it('a locked box behind the drawing does not refuse the click', () => {
    const scene = new Scene()
    const box = boxUnderDrawing(scene)
    scene.set_nodes_locked(Uint8Array.of(0), BigUint64Array.of(box), true)
    const { tool, onToast } = harness(scene)
    tool.onPointerDown(null, down(0.5, 0.5))

    expect(onToast).not.toHaveBeenCalled()
    expect(tool.snapConstraint()?.constraintPlane?.point[2]).toBeCloseTo(1.5, 9)
  })
})
