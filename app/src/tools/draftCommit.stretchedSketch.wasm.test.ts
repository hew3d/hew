/**
 * Drawing on a tilted sketch inside an unevenly scaled component: the draft
 * plane's normal is mapped through the pose as a direction, not as a normal,
 * so the draft opens on a plane the drawn points do not lie on. Real
 * compiled wasm module.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { addDraftSegment, runDraft } from './draftCommit'
import type { Scene as WasmScene } from '../wasm/loader'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

function makeBox(scene: Scene): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[0, 0], [1, 0], [1, 1], [0, 1]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

type P = [number, number, number]

describe.each([
  { pose: 'evenly scaled', sx: 2, sy: 2, sz: 2 },
  { pose: 'stretched along x', sx: 2, sy: 1, sz: 1 },
])('a tilted sketch in a component $pose', ({ sx, sy, sz }) => {
  it('takes another segment drawn on it', () => {
    const scene = new Scene()
    const instance = scene.make_component(new Uint8Array([0]), new BigUint64Array([makeBox(scene)]))
    // A definition-owned sketch on the 45 degree plane x + z = 5, drawn
    // before the component is stretched.
    const n = Math.SQRT1_2
    const d = scene.draft_begin_plane_in_instance(instance, 5, 0, 0, n, 0, n, 'Line')
    addDraftSegment(scene as unknown as WasmScene, d, [5, 0, 0], [5, 1, 0])
    const sketch = (JSON.parse(scene.draft_end(d)) as { sketches: number[] }).sketches[0]
    expect(sketch).toBeDefined()

    scene.transform_instance(instance, new Float64Array([sx, 0, 0, 0, 0, sy, 0, 0, 0, 0, sz, 0]))
    // World points on the stretched plane: local (5,0,0) -> (4,0,1) mapped.
    const a: P = [5 * sx, 0, 0]
    const b: P = [4 * sx, 0, 1 * sz]
    expect(() =>
      runDraft(scene as unknown as WasmScene, { kind: 'sketch', handle: BigInt(sketch), instance }, 'Line', (draft) =>
        addDraftSegment(scene as unknown as WasmScene, draft, a, b),
      ),
    ).not.toThrow()
  })
})
