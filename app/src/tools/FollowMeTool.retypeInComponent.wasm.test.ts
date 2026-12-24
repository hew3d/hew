/**
 * Retyping a sweep made inside a component. A grouped placement is edited in
 * the component's own context (no explode session). Today the replay passes
 * the profile's pre-undo handles, which the undo re-keyed.
 * Real compiled wasm module.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { FollowMeTool } from './FollowMeTool'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import { requiresPreview } from '../test/requiresPreview'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

type P = [number, number, number]

function closedLoop(scene: Scene, sketch: bigint, pts: P[]): void {
  pts.forEach((a, i) => {
    const b = pts[(i + 1) % pts.length]
    scene.sketch_add_segment(sketch, a[0], a[1], a[2], b[0], b[1], b[2])
  })
}

/** A component holding a unit box, its placement inside a group, plus a small
 *  square in the component, standing just under the box's top front edge. */
function setup() {
  const scene = new Scene()
  const ground = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  closedLoop(scene, ground, [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]])
  const box = scene.extrude_region(ground, scene.sketch_regions(ground)[0], 1)
  const comp = scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
  const [inst] = [...scene.instance_ids()]
  // A grouped placement is edited in the component's own context.
  scene.group_nodes(new Uint8Array([2]), new BigUint64Array([inst]))
  // The plane is given in world space, the segments in the definition's.
  const profile = scene.begin_sketch_on_plane_in_instance(inst, 0.5, 0, 0, 1, 0, 0)
  closedLoop(scene, profile, [[0.5, -0.1, 0.9], [0.5, 0, 0.9], [0.5, 0, 1], [0.5, -0.1, 1]])
  return { scene, comp, inst }
}

describe('retyping a Follow Me sweep made inside a component', () => {
  it('raises no refusal when a station count is typed after the sweep', (ctx) => {
    requiresPreview(ctx, 'follow-me-twist')
    const { scene, comp, inst } = setup()
    const onToast = vi.fn()
    const onCommit = vi.fn()
    const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), onCommit, onToast, vi.fn(), [])
    tool.setEditContext({ kind: 'instance', id: inst, component: comp })

    const top: Ray = { origin: [0.5, 0.5, 5], direction: [0, 0, -1] }
    tool.onPointerDown(null, top) // path: the box's top face
    const side: Ray = { origin: [5, -0.05, 0.95], direction: [-1, 0, 0] }
    tool.onPointerDown(null, side) // profile
    tool.onPointerUp(null, side)
    // Sanity: the sweep itself was made.
    expect(onToast).not.toHaveBeenCalled()
    expect(onCommit).toHaveBeenCalledTimes(1)

    for (const key of [...'8s', 'Enter']) tool.onKey({ key } as KeyboardEvent)

    // Redone, or blocked before it was tried; never a refusal afterwards.
    expect(onToast).not.toHaveBeenCalled()
  })
})
