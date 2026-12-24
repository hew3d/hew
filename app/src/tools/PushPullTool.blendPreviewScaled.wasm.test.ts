/**
 * Push/Pull through a scaled instance: the verdict and the commit take the
 * drag in the member's own units, but the fillet preview is handed the world
 * distance, so it describes a push at the wrong depth. Real compiled wasm
 * module (which also shows the preview accepts a definition member).
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { PushPullTool } from './PushPullTool'
import { resolveHover } from './filletPick'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { Snap } from './types'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })
const on = (x: number, y: number, z: number, kind: Snap['kind'] = 'face'): Snap => ({ x, y, z, kind })

describe('Push/Pull on a fillet of a component placed at 2x', () => {
  it('previews the fillet effects at the depth the push will have', () => {
    const scene = new Scene()
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    const c = [[0, 0], [0.1, 0], [0.1, 0.06], [0, 0.06]]
    for (let i = 0; i < 4; i++) {
      const a = c[i]
      const b = c[(i + 1) % 4]
      scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
    }
    const box = scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 0.04)
    const front = resolveHover(scene, down(0.05, 0.0002), { noPropagate: false, worldPerPixel: null })
    if (front.kind !== 'edge') throw new Error(`the front edge: ${front.kind}`)
    scene.blend_edges(
      box,
      JSON.stringify({ edges: front.chain.edges.map(String), profile: { kind: 'round', radius: 0.01, segments: 6 }, corners: 'default' }),
    )
    const instance = scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
    scene.transform_instance(instance, new Float64Array([2, 0, 0, 0, 0, 2, 0, 0, 0, 0, 2, 0]))
    const component = scene.instance_def(instance)

    const tool = new PushPullTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn())
    tool.setEditContext({ kind: 'instance', id: instance, component: component! })
    tool.setFaceEligibility(() => true)

    // A facet of the fillet, seen from above.
    const ray = down(0.1, 0.004)
    const pick = scene.pick_face(...ray.origin, ...ray.direction)!
    const face = pick.face()
    expect(scene.blend_of_face(pick.object(), face)).toBeDefined()
    const z = ray.origin[2] - pick.depth()
    const nrm = scene.face_normal(pick.object(), face)!
    pick.free()

    const preview = vi.spyOn(scene, 'push_pull_blend_preview')
    const verdict = vi.spyOn(scene, 'push_pull_verdict')
    const d = -0.006 // world meters, into the solid
    tool.onPointerMove(on(0.1, 0.004, z), ray)
    tool.onPointerDown(on(0.1, 0.004, z), ray)
    const to = on(0.1 + nrm[0] * d, 0.004 + nrm[1] * d, z + nrm[2] * d, 'endpoint')
    tool.onPointerMove(to, ray)

    expect(preview).toHaveBeenCalled()
    expect(verdict).toHaveBeenCalled()
    const asked = verdict.mock.calls.at(-1)![2]
    expect(asked, 'the verdict is asked in member units').toBeCloseTo(d / 2, 4)
    expect(preview.mock.calls.at(-1)![2]).toBeCloseTo(asked, 9)
  })
})
