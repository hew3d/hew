/**
 * Follow Me with a path picked, then an undo that removes the path before the
 * profile click. The tool keeps the removed path, so the click is refused by
 * the kernel after the attempt.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { FollowMeTool } from './FollowMeTool'
import type { Scene as WasmScene } from '../wasm/loader'
import { undo } from './staleGesture.kit'
import { pathAndProfile, pathRay, profileRay } from './followMeGesture.kit'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

function harness() {
  const scene = new Scene()
  pathAndProfile(scene, 3)
  const onToast = vi.fn()
  const onCommit = vi.fn()
  const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), onCommit, onToast, vi.fn(), [])
  tool.onPointerDown(null, pathRay)
  return { scene, tool, onToast, onCommit }
}

describe('Follow Me, an undo while a path is picked', () => {
  it('GUARD without the undo the profile click sweeps', () => {
    const { tool, onToast, onCommit } = harness()
    tool.onPointerMove(null, profileRay)
    tool.onPointerDown(null, profileRay)
    tool.onPointerUp(null, profileRay)
    expect(onToast).not.toHaveBeenCalled()
    expect(onCommit).toHaveBeenCalledTimes(1)
  })

  it('does not refuse the profile click after the undo removed the path', () => {
    const { scene, tool, onToast } = harness()
    undo(scene, tool)
    tool.onPointerMove(null, profileRay)
    tool.onPointerDown(null, profileRay)
    tool.onPointerUp(null, profileRay)
    expect(onToast.mock.calls).toEqual([])
  })
})
