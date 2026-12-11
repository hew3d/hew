/**
 * Ruling 4 (take back one's own last commit), Protractor: after an angle guide
 * commits, typing a second angle REPLACES the guide (RetypeWindow recipe),
 * netting ONE undo step. Real compiled wasm scene, real tool class.
 * Written first: fails on the base (retype ADDS a second guide).
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { ProtractorTool } from './ProtractorTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const __dirname = fileURLToPath(new URL('.', import.meta.url))
const RAY: Ray = { origin: [0, 0, 0], direction: [0, 0, -1] }

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const snap = (o: Partial<Snap>): Snap => ({ x: 0, y: 0, z: 0, kind: 'ground', ...o })
const key = (k: string) => ({ key: k, repeat: false, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent
const typeAndEnter = (tool: ProtractorTool, buf: string): void => {
  for (const ch of buf) tool.onKey(key(ch))
  tool.onKey(key('Enter'))
}

function placeGuide() {
  const scene = new Scene()
  const tool = new ProtractorTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn())
  const depth = scene.undo_depth()
  tool.onPointerDown(snap({ x: 0, y: 0, z: 0 }), RAY)
  tool.onPointerDown(snap({ x: 1, y: 0, z: 0 }), RAY)
  typeAndEnter(tool, '30')
  expect(scene.guide_ids().length).toBe(1)
  return { scene, tool, depth }
}

/** Angle in degrees of the single guide's direction from +X. */
function onlyGuideDeg(scene: Scene): number {
  const ids = Array.from(scene.guide_ids())
  expect(ids.length).toBe(1)
  const g = scene.guide_geometry(ids[0])!
  return Math.atan2(g[4], g[3]) * (180 / Math.PI)
}

describe('ProtractorTool retype REPLACES the angle guide (ruling 4)', () => {
  it('sanity: the first commit is a guide at 30 degrees', () => {
    const { scene } = placeGuide()
    expect(onlyGuideDeg(scene)).toBeCloseTo(30, 6)
  })

  it('30 then retyped 45 leaves exactly one guide, at 45', () => {
    const { scene, tool } = placeGuide()
    typeAndEnter(tool, '45')
    expect(scene.guide_ids().length).toBe(1)
    expect(onlyGuideDeg(scene)).toBeCloseTo(45, 6)
  })

  it('one undo removes the retyped guide entirely; redo restores 45', () => {
    const { scene, tool, depth } = placeGuide()
    typeAndEnter(tool, '45')
    expect(scene.undo_depth()).toBe(depth + 1)
    scene.scene_undo().free()
    expect(scene.guide_ids().length).toBe(0)
    expect(scene.undo_depth()).toBe(depth)
    scene.scene_redo().free()
    expect(onlyGuideDeg(scene)).toBeCloseTo(45, 6)
  })
})
