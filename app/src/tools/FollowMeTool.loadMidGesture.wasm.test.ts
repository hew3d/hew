/**
 * Follow Me with a path picked on one document, then another document is
 * loaded. The tool keeps the old path handles, which name the new document's
 * geometry, so the profile click sweeps along a path the person never picked.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { FollowMeTool } from './FollowMeTool'
import type { Scene as WasmScene } from '../wasm/loader'
import { load } from './staleGesture.kit'
import { pathAndProfile, pathRay, profileRay } from './followMeGesture.kit'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

describe('Follow Me, a document load while a path is picked', () => {
  it('does not sweep in the loaded document on the profile click', () => {
    const other = new Scene()
    pathAndProfile(other, 5)
    const bytes = other.save()

    const scene = new Scene()
    pathAndProfile(scene, 3)
    const onToast = vi.fn()
    const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, vi.fn(), [])
    tool.onPointerDown(null, pathRay)
    load(scene, bytes, tool)
    tool.onPointerMove(null, profileRay)
    tool.onPointerDown(null, profileRay)
    tool.onPointerUp(null, profileRay)

    expect(scene.object_ids()).toHaveLength(0)
    expect(scene.history_memory().undo_steps()).toBe(0)
    expect(onToast.mock.calls).toEqual([])
  })
})
