/**
 * A Arc gesture anchored on a face, then an undo that removes the face's
 * object before the next click. The tool keeps the removed handles, so the
 * click is refused by the kernel after the attempt.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { ArcTool } from './ArcTool'
import type { Scene as WasmScene } from '../wasm/loader'
import { click, makeBox, undo } from './staleGesture.kit'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

function harness() {
  const scene = new Scene()
  makeBox(scene)
  const onToast = vi.fn()
  const tool = new ArcTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, vi.fn(), vi.fn())
  return { scene, tool, onToast }
}

describe('Arc, an undo while a face gesture is armed', () => {
  it('GUARD without the undo the same clicks draw on the face', () => {
    const { scene, tool, onToast } = harness()
    const before = scene.history_memory().undo_steps()
    click(tool, 0.2, 0.2)
    click(tool, 0.8, 0.2)
    click(tool, 0.5, 0.5)
    expect(onToast).not.toHaveBeenCalled()
    expect(scene.history_memory().undo_steps()).toBeGreaterThan(before)
  })

  it('does not refuse the next click after the undo removed the anchored object', () => {
    const { scene, tool, onToast } = harness()
    click(tool, 0.2, 0.2)
    click(tool, 0.8, 0.2)
    undo(scene, tool)
    expect(scene.object_ids()).toHaveLength(0)
    click(tool, 0.5, 0.5)
    expect(onToast.mock.calls).toEqual([])
  })
})
