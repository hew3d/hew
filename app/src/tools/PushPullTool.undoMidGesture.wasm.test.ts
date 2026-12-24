/**
 * A Push/Pull drag on a face, then an undo that removes the face's object
 * before the second click. The drag survives on the removed handles, so the
 * click is refused by the kernel after the attempt.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { PushPullTool } from './PushPullTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { click, makeBox, on, undo } from './staleGesture.kit'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const up: Ray = { origin: [5.5, 0.5, 1.5], direction: [-1, 0, 0] }

function harness() {
  const scene = new Scene()
  makeBox(scene)
  const onToast = vi.fn()
  const onCommit = vi.fn()
  const tool = new PushPullTool(scene as unknown as WasmScene, new THREE.Group(), onCommit, onToast)
  return { scene, tool, onToast, onCommit }
}

describe('Push/Pull, an undo while a face drag is armed', () => {
  it('GUARD without the undo the same clicks push the face', () => {
    const { tool, onToast, onCommit } = harness()
    click(tool, 0.5, 0.5)
    tool.onPointerMove(on(0.5, 0.5, 1.5), up)
    tool.onPointerDown(on(0.5, 0.5, 1.5), up)
    expect(onToast).not.toHaveBeenCalled()
    expect(onCommit).toHaveBeenCalledTimes(1)
  })

  it('does not refuse the next click after the undo removed the dragged object', () => {
    const { scene, tool, onToast } = harness()
    click(tool, 0.5, 0.5)
    undo(scene, tool)
    expect(scene.object_ids()).toHaveLength(0)
    tool.onPointerMove(on(0.5, 0.5, 1.5), up)
    tool.onPointerDown(on(0.5, 0.5, 1.5), up)
    expect(onToast.mock.calls).toEqual([])
  })
})
