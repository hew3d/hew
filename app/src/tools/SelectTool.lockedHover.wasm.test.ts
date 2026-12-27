/**
 * Select's "Locked" line beside the cursor, against the REAL compiled wasm
 * kernel.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { SelectTool } from './SelectTool'
import type { Ray } from '../viewport/math'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const down = (x: number): Ray => ({ origin: [x, 0.5, 10], direction: [0, 0, -1] })

function box(scene: Scene, x0: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[x0, 0], [x0 + 1, 0], [x0 + 1, 1], [x0, 1]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

describe('SelectTool — the line over a locked thing', () => {
  it('shows over a locked solid and follows the lock, without the pointer moving', () => {
    const scene = new Scene()
    const locked = box(scene, 0)
    box(scene, 3)
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([locked]), true)
    const tool = new SelectTool(scene as unknown as WasmScene, vi.fn())
    tool.onPointerMove(null, down(0.5))
    expect(tool.hoverHint()).toBe('Locked')
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([locked]), false)
    expect(tool.hoverHint()).toBeNull()
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([locked]), true)
    tool.onPointerMove(null, down(3.5))
    expect(tool.hoverHint()).toBeNull()
    tool.onPointerMove(null, down(0.5))
    tool.onPointerLeave()
    expect(tool.hoverHint()).toBeNull()
    scene.free()
  })

  it('shows over a solid in a locked group, and not over a drawn line or a guide on it', () => {
    const scene = new Scene()
    const obj = box(scene, 0)
    const group = scene.group_nodes(new Uint8Array([0]), new BigUint64Array([obj]))
    scene.set_nodes_locked(new Uint8Array([1]), new BigUint64Array([group]), true)
    const tool = new SelectTool(scene as unknown as WasmScene, vi.fn())
    tool.onPointerMove(null, down(0.5))
    expect(tool.hoverHint()).toBe('Locked')
    tool.onPointerMove({ x: 0.5, y: 0.5, z: 1, kind: 'on-edge', sketch: 1n }, down(0.5))
    expect(tool.hoverHint()).toBeNull()
    tool.onPointerMove({ x: 0.5, y: 0.5, z: 1, kind: 'on-guide' }, down(0.5))
    expect(tool.hoverHint()).toBeNull()
    scene.free()
  })

  it('asks about the group a click would select, not the member under the cursor', () => {
    const scene = new Scene()
    const locked = box(scene, 0)
    const free = box(scene, 3)
    scene.group_nodes(new Uint8Array([0, 0]), new BigUint64Array([locked, free]))
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([locked]), true)
    const tool = new SelectTool(scene as unknown as WasmScene, vi.fn())
    tool.onPointerMove(null, down(3.5))
    expect(tool.hoverHint()).toBe('Locked')
    scene.free()
  })

  it('asks the resolver the click uses, inside an entered group', () => {
    const scene = new Scene()
    const locked = box(scene, 0)
    const free = box(scene, 3)
    scene.group_nodes(new Uint8Array([0, 0]), new BigUint64Array([locked, free]))
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([locked]), true)
    const tool = new SelectTool(scene as unknown as WasmScene, vi.fn(), () => ({ kind: 'object', id: free }))
    tool.onPointerMove(null, down(3.5))
    expect(tool.hoverHint()).toBeNull()
    scene.free()
  })
})
