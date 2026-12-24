/**
 * Audit reproductions for DeformTool against the real compiled wasm module.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { DeformTool } from './DeformTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

describe('DeformTool audit (real kernel)', () => {
  // F6
  it('a locked solid is shown locked at the click, before any drag starts', () => {
    const scene = new Scene()
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    const pts = [[0, 0], [1, 0], [1, 1], [0, 1]]
    pts.forEach((a, i) => {
      const b = pts[(i + 1) % 4]
      scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
    })
    const id = scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([id]), true)

    const root = new THREE.Group()
    const g = new THREE.Group()
    g.name = `Object_${id}`
    const mesh = new THREE.Mesh(new THREE.BoxGeometry(1, 1, 1), new THREE.MeshBasicMaterial())
    mesh.position.set(0.5, 0.5, 0.5)
    g.add(mesh)
    root.add(g)
    root.updateMatrixWorld(true)

    const onToast = vi.fn()
    const tool = new DeformTool(
      scene as unknown as WasmScene, new THREE.Group(), root, [{ kind: 'object', id }], vi.fn(), onToast, vi.fn(), 'twist',
    )
    const ray: Ray = { origin: [0.8, 0.5, 5], direction: [0, 0, -1] }
    tool.onPointerMove(null, ray)
    tool.onPointerDown(null, ray)
    expect(tool.capturingInput(), 'a drag started on a locked solid').toBe(false)
    const said = [tool.statusHint(), ...onToast.mock.calls.map((c) => String(c[0]))].join(' ')
    expect(said).toMatch(/Locked/)
    scene.free()
  })
})
