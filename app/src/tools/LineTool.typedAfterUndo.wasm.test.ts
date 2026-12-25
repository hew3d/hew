/**
 * An undo in the middle of a Line chain leaves the chain running (the rubber
 * band follows and the next click continues it), but the closed retype
 * window stays in its ended state and refuses a typed length as "Line
 * already finished". Real compiled wasm module.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { LineTool } from './LineTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { Snap } from './types'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })
const on = (x: number, y: number, z: number, kind: Snap['kind'] = 'face'): Snap => ({ x, y, z, kind })
/** Hover then click (x, y, z) from above. */
function click(tool: LineTool, x: number, y: number, z: number): void {
  tool.onPointerMove(on(x, y, z, 'ground'), down(x, y))
  tool.onPointerDown(on(x, y, z, 'ground'), down(x, y))
}
/** As the Viewport's runUndo, after it has ended the post-commit window. */
function undo(scene: Scene, tool: LineTool): void {
  scene.scene_undo().free()
  tool.onHistoryChanged()
}

describe('Line, a length typed after an undo mid-chain', () => {
  // Expected to fail: after Undo mid-chain a typed length says the line is finished.
  // Viewport.undoEnds pins that message, so it waits for the maintainer.
  it.fails('draws the next segment instead of saying the line is finished', () => {
    const scene = new Scene()
    const measurement = vi.fn()
    const tool = new LineTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), measurement)
    click(tool, 0, 0, 0)
    click(tool, 1, 0, 0)
    click(tool, 1, 1, 0)
    // As the Viewport's runUndo: end the post-commit window, undo, tell the tool.
    tool.endRetype()
    undo(scene, tool)
    expect(tool.capturingInput(), 'the chain is still live').toBe(true)
    const steps = scene.history_memory().undo_steps()

    measurement.mockClear()
    tool.onPointerMove(on(3, 1, 0, 'ground'), down(3, 1))
    tool.onKey({ key: '2' } as KeyboardEvent)
    expect(measurement.mock.calls.at(-1)?.[1]?.blocked).toBeUndefined()
    tool.onKey({ key: 'Enter' } as KeyboardEvent)
    expect(scene.history_memory().undo_steps()).toBeGreaterThan(steps)
  })
})
