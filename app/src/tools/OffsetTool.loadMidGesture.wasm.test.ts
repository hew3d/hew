/**
 * An Offset drag armed on one document, then another document is loaded. The
 * drag keeps the old face handle, which names a face of the new document, so
 * the next click draws an offset the person never asked for.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { OffsetTool } from './OffsetTool'
import type { Scene as WasmScene } from '../wasm/loader'
import { click, load, makeBox } from './staleGesture.kit'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

describe('Offset, a document load while a face drag is armed', () => {
  it('GUARD without the load the same clicks offset the face', () => {
    const scene = new Scene()
    makeBox(scene, 1)
    const onToast = vi.fn()
    const tool = new OffsetTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, vi.fn())
    const before = scene.history_memory().undo_steps()
    click(tool, 0.5, 0.5)
    click(tool, 0.1, 0.5)
    expect(onToast).not.toHaveBeenCalled()
    expect(scene.history_memory().undo_steps()).toBeGreaterThan(before)
  })

  it('leaves the loaded document untouched on the next click', () => {
    const other = new Scene()
    makeBox(other, 2)
    const bytes = other.save()

    const scene = new Scene()
    makeBox(scene, 1)
    const onToast = vi.fn()
    const tool = new OffsetTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, vi.fn())
    click(tool, 0.5, 0.5)
    load(scene, bytes, tool)
    click(tool, 0.1, 0.5)

    expect(scene.history_memory().undo_steps()).toBe(0)
    expect(onToast.mock.calls).toEqual([])
  })
})
