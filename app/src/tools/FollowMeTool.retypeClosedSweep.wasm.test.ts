/**
 * After a full sweep around a closed path the status line offers to redo it
 * with a twist, end size or stations, and the kernel refuses each of them.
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
import { requiresPreview } from '../test/requiresPreview'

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

const down: Ray = { origin: [1, 0, 5], direction: [0, 0, -1] }
const profileRay: Ray = { origin: [-3, 0, 0.2], direction: [1, 0, 0] }

describe('FollowMeTool: retype after a full sweep of a closed path', () => {
  it.for(['30deg', '40%', '8s'])('does not offer what it then refuses (%s)', (text, ctx) => {
    requiresPreview(ctx, 'follow-me-twist')
    const scene = new Scene()
    const path = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    loop(scene, path, [[0, 0, 0], [4, 0, 0], [4, 4, 0], [0, 4, 0]])
    const profile = scene.begin_sketch_on_plane(2, 0, 0, 1, 0, 0)
    loop(scene, profile, [[2, -0.2, 0], [2, 0.2, 0], [2, 0.2, 0.4], [2, -0.2, 0.4]])
    const onToast = vi.fn()
    const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, vi.fn(), [])
    tool.onPointerDown(null, down) // path
    tool.onPointerDown(null, profileRay)
    tool.onPointerUp(null, profileRay) // full sweep
    expect(scene.object_ids().length).toBe(1)
    expect(onToast).not.toHaveBeenCalled()

    const offered = /Type a twist/.test(tool.statusHint())
    if (offered) for (const k of [...text, 'Enter']) tool.onKey({ key: k } as KeyboardEvent)
    expect(onToast.mock.calls).toEqual([])
  })
})
