/**
 * A locked solid may be a path, but not merged into. The profile stage still
 * offers Ctrl/Cmd-click to merge, and that click is refused.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { FollowMeTool } from './FollowMeTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm')) })
})

type P = [number, number, number]
function loop(scene: Scene, sketch: bigint, c: P[]): void {
  c.forEach((a, i) => {
    const b = c[(i + 1) % c.length]
    scene.sketch_add_segment(sketch, a[0], a[1], a[2], b[0], b[1], b[2])
  })
}

const top: Ray = { origin: [0.5, 0.5, 5], direction: [0, 0, -1] }
const side: Ray = { origin: [5, -0.05, 0.95], direction: [-1, 0, 0] }

/** A locked unit box and a small square standing across its top front edge,
 *  with the tool at the profile stage on the box's top face, hovering it. */
function setup() {
  const scene = new Scene()
  const ground = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  loop(scene, ground, [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]])
  const box = scene.extrude_region(ground, scene.sketch_regions(ground)[0], 1)
  const profile = scene.begin_sketch_on_plane(0.5, 0, 0, 1, 0, 0)
  loop(scene, profile, [[0.5, -0.1, 0.9], [0.5, 0, 0.9], [0.5, 0, 1], [0.5, -0.1, 1]])
  scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([box]), true)
  const onToast = vi.fn()
  const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, vi.fn(), [])
  tool.onPointerDown(null, top) // path
  tool.onPointerMove(null, side) // hover the profile
  return { tool, onToast }
}

describe('FollowMeTool: merge offer on a locked solid', () => {
  it('does not offer a merge that the click would refuse', () => {
    // The refusal the offer leads to.
    const clicked = setup()
    clicked.tool.setMergeModifier(true)
    clicked.tool.onPointerDown(null, side)
    clicked.tool.onPointerUp(null, side)
    expect(clicked.onToast.mock.calls[0]?.[1]).toBe('LockedNode')

    expect(setup().tool.statusHint()).not.toContain('merge')
  })
})
