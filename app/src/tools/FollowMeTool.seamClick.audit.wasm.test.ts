/**
 * A click that lands just behind a closed path's seam, with the pointer
 * trembling by a pixel between press and release, is still a click: it sweeps
 * the whole loop, not the stub the tremble measures.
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

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

function loop(scene: Scene, sketch: bigint, c: Array<[number, number, number]>): void {
  for (let i = 0; i < c.length; i++) {
    const a = c[i]
    const b = c[(i + 1) % c.length]
    scene.sketch_add_segment(sketch, a[0], a[1], a[2], b[0], b[1], b[2])
  }
}

/** A ray at 45 degrees through the profile's centre, meeting the ground at 2 + dx. */
function throughProfile(dx: number): Ray {
  const d = new THREE.Vector3(dx, 0, -0.2).normalize()
  const o = new THREE.Vector3(2, 0, 0.2).addScaledVector(d, -5)
  return { origin: [o.x, o.y, o.z], direction: [d.x, d.y, d.z] }
}

describe('Follow Me click beside a closed path seam', () => {
  for (const dx of [-0.1, 0.1]) {
    for (const drift of [-0.004, 0.004]) {
      it(`sweeps the whole loop (press ${dx}, drift ${drift})`, () => {
        const scene = new Scene()
        const path = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
        loop(scene, path, [[0, 0, 0], [4, 0, 0], [4, 4, 0], [0, 4, 0]])
        const profile = scene.begin_sketch_on_plane(2, 0, 0, 1, 0, 0)
        loop(scene, profile, [[2, -0.2, 0], [2, 0.2, 0], [2, 0.2, 0.4], [2, -0.2, 0.4]])
        const onToast = vi.fn()
        const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, vi.fn())
        tool.onPointerDown(null, { origin: [1, 0, 5], direction: [0, 0, -1] })
        const press = throughProfile(dx)
        const release = throughProfile(dx + drift)
        const screen = (x: number) => (tool as { onPointerScreenMove?: (x: number, y: number) => void }).onPointerScreenMove?.(x, 100)
        tool.onPointerMove(null, press)
        screen(100)
        tool.onPointerDown(null, press)
        tool.onPointerMove(null, release)
        screen(101)
        tool.onPointerUp(null, release)

        expect(onToast).not.toHaveBeenCalled()
        expect(scene.object_ids()).toHaveLength(1)
        expect(scene.object_bounds(scene.object_ids()[0])[4]).toBeGreaterThan(3.5)
      })
    }
  }
})
