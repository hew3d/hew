/**
 * On a closed path the drag starts at the forward arc length of the press, so
 * a press just behind the seam starts almost a full lap along. A short drag
 * from there then sweeps nearly, or exactly, the whole loop.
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

function loop(scene: Scene, sketch: bigint, c: Array<[number, number, number]>): void {
  for (let i = 0; i < c.length; i++) {
    const a = c[i]
    const b = c[(i + 1) % c.length]
    scene.sketch_add_segment(sketch, a[0], a[1], a[2], b[0], b[1], b[2])
  }
}

const down = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })

/** A ray at 45 degrees that hits the profile at its centre (2, 0, 0.2) and
 *  meets the ground at x = 2 + dx. */
function throughProfile(dx: number): Ray {
  const d = new THREE.Vector3(dx, 0, -0.2).normalize()
  const o = new THREE.Vector3(2, 0, 0.2).addScaledVector(d, -5)
  return { origin: [o.x, o.y, o.z], direction: [d.x, d.y, d.z] }
}

/** Pick a 4 x 4 closed path, press on the profile with `press`, drag to `to`
 *  on the path and release. Returns the swept solid's bounds. */
function dragSweep(press: Ray, to: Ray): number[] {
  const scene = new Scene()
  const path = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  loop(scene, path, [[0, 0, 0], [4, 0, 0], [4, 4, 0], [0, 4, 0]])
  const profile = scene.begin_sketch_on_plane(2, 0, 0, 1, 0, 0)
  loop(scene, profile, [[2, -0.2, 0], [2, 0.2, 0], [2, 0.2, 0.4], [2, -0.2, 0.4]])
  const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn())

  tool.onPointerDown(null, down(1, 0)) // the path
  tool.onPointerDown(null, press) // the profile: arms the drag
  expect(scene.object_ids().length).toBe(0)
  tool.onPointerMove(null, to)
  tool.onPointerUp(null, to)

  expect(scene.object_ids().length).toBe(1)
  return Array.from(scene.object_bounds(scene.object_ids()[0]))
}

// A press slightly to either side of the seam: one of the two is behind it,
// whichever way the walk runs. A drag of about 1 m along the bottom edge must
// stay on that edge (the far edge of the loop is at y = 4).
describe('Follow Me closed-path drag pressed beside the seam', () => {
  for (const [side, dx] of [['low-x', -0.1], ['high-x', 0.1]] as const) {
    for (const [way, x] of [['toward low x', 1], ['toward high x', 3]] as const) {
      it(`sweeps only the dragged metre: press on the ${side} side, drag ${way}`, () => {
        const bounds = dragSweep(throughProfile(dx), down(x, 0))
        expect(bounds[4]).toBeLessThan(1) // max y
      })
    }
  }
})
