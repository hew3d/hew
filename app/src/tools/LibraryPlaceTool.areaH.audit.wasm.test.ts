/** Audit: cursor paste while the drawing axes are turned. */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { LibraryPlaceTool, type LibraryInsertResult } from './LibraryPlaceTool'

const here = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

function box(scene: Scene): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[1, 1], [3, 1], [3, 2], [1, 2]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

const size = (scene: Scene, id: bigint): number[] => {
  const b = scene.object_bounds(id)
  return [b[3] - b[0], b[4] - b[1], b[5] - b[2]].map((v) => Math.round(v * 1000) / 1000)
}

describe('Paste at the cursor with the drawing axes turned', () => {
  // H8
  it('keeps the orientation of what was copied', () => {
    const scene = new Scene()
    const obj = box(scene)
    const c = Math.cos(Math.PI / 6)
    const s = Math.sin(Math.PI / 6)
    scene.set_axes(0, 0, 0, c, s, 0, -s, c, 0)
    const bytes = scene.extract_clipboard(new Uint8Array([0]), new BigUint64Array([obj]), '[]', 'w')
    const orientation = Array.from(scene.extract_clipboard_placement(new Uint8Array([0]), new BigUint64Array([obj]), '[]')!)
    let placed: LibraryInsertResult | null = null
    const tool = new LibraryPlaceTool(
      scene as unknown as WasmScene,
      new THREE.Group(),
      { bytes, sourceId: null, contentHash: null, origin: 'w:independent', orientation, displayName: 'Pasted objects', ghost: new THREE.Group(), bboxMin: [0, 0, 0], bboxMax: [2, 1, 1] },
      (r) => { placed = r },
      vi.fn(),
      vi.fn(),
    )
    tool.onPointerDown({ x: 10, y: 10, z: 0 } as never, { origin: [0, 0, 5], direction: [0, 0, -1] } as never)
    expect(placed).not.toBeNull()
    expect(size(scene, placed!.rootIds[0])).toEqual(size(scene, obj))
  })
})
