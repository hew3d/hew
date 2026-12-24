/**
 * A Push/Pull drag armed on one document, then another document is loaded.
 * The drag keeps the old face handle, which names a face of the new document,
 * so the next click pushes geometry the person never picked.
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
import { click, load, makeBox, on } from './staleGesture.kit'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const up: Ray = { origin: [5.5, 0.5, 1.5], direction: [-1, 0, 0] }

describe('Push/Pull, a document load while a face drag is armed', () => {
  it('leaves the loaded document untouched on the next click', () => {
    const other = new Scene()
    makeBox(other, 2)
    const bytes = other.save()

    const scene = new Scene()
    makeBox(scene, 1)
    const onToast = vi.fn()
    const tool = new PushPullTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast)
    click(tool, 0.5, 0.5)
    load(scene, bytes, tool)
    tool.onPointerMove(on(0.5, 0.5, 1.5), up)
    tool.onPointerDown(on(0.5, 0.5, 1.5), up)

    const box = scene.object_ids()[0]
    expect(scene.object_bounds(box)[5]).toBeCloseTo(2, 6)
    expect(scene.history_memory().undo_steps()).toBe(0)
    expect(onToast.mock.calls).toEqual([])
  })
})
