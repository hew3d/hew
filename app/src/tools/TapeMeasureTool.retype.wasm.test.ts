/**
 * Ruling 4 (take back one's own last commit), Tape Measure: after a parallel
 * guide commits, typing a second distance REPLACES the guide (RetypeWindow
 * recipe: stamp history_generation, scene_undo its own entries, re-commit),
 * netting ONE undo step. Real compiled wasm scene, real tool class.
 * Written first: fails on the base (retype ADDS a second guide).
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { TapeMeasureTool } from './TapeMeasureTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const __dirname = fileURLToPath(new URL('.', import.meta.url))
const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }

beforeAll(async () => {
  await init({ module_or_path: await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const snap = (o: Partial<Snap>): Snap => ({ x: 0, y: 0, z: 0, kind: 'ground', ...o })
const key = (k: string) => ({ key: k, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent
const typeAndEnter = (tool: TapeMeasureTool, buf: string): void => {
  for (const ch of buf) tool.onKey(key(ch))
  tool.onKey(key('Enter'))
}

/** An axis-parallel guide committed from an on-axis snap, 1 m off the axis. */
function placeGuide() {
  const scene = new Scene()
  const tool = new TapeMeasureTool(
    scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn(), vi.fn(), false,
  )
  const depth = scene.undo_depth()
  tool.onPointerDown(snap({ x: 2, y: 0, z: 0, kind: 'on-axis', direction: [1, 0, 0] }), RAY)
  tool.onPointerMove(snap({ x: 2, y: 1, z: 0 }), RAY)
  tool.onPointerDown(snap({ x: 2, y: 1, z: 0 }), RAY)
  expect(scene.guide_ids().length).toBe(1)
  return { scene, tool, depth }
}

/** Offset of the single guide from the X axis (its origin's y), in meters. */
function onlyGuideY(scene: Scene): number {
  const ids = Array.from(scene.guide_ids())
  expect(ids.length).toBe(1)
  return scene.guide_geometry(ids[0])![1]
}

describe('TapeMeasureTool retype REPLACES the parallel guide (ruling 4)', () => {
  it('3 Enter then 5 Enter leaves exactly one guide, at the 5 distance', () => {
    const { scene, tool } = placeGuide()
    typeAndEnter(tool, '3')
    expect(scene.guide_ids().length).toBe(1)
    expect(onlyGuideY(scene)).toBeCloseTo(3, 9)
    typeAndEnter(tool, '5')
    expect(scene.guide_ids().length).toBe(1)
    expect(onlyGuideY(scene)).toBeCloseTo(5, 9)
  })

  it('one undo removes the retyped guide entirely; redo restores it at 5', () => {
    const { scene, tool, depth } = placeGuide()
    typeAndEnter(tool, '3')
    typeAndEnter(tool, '5')
    expect(scene.undo_depth()).toBe(depth + 1)
    scene.scene_undo().free()
    expect(scene.guide_ids().length).toBe(0)
    expect(scene.undo_depth()).toBe(depth)
    scene.scene_redo().free()
    expect(onlyGuideY(scene)).toBeCloseTo(5, 9)
  })
})
