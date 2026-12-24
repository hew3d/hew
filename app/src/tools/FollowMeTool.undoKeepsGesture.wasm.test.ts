/**
 * An undo ends a Follow Me gesture only when it took away or moved what the
 * gesture is anchored to. Undoing something else leaves it running.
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
  // The last step, away from the path and the profile.
  const other = scene.draft_begin_plane(0, 0, 5, 0, 0, 1, 'Line')
  scene.draft_add_segment(other, 20, 20, 5, 21, 20, 5).free()
  scene.draft_end(other)
  const onToast = vi.fn()
  const onCommit = vi.fn()
  const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), onCommit, onToast, vi.fn(), [])
  tool.onPointerDown(null, pathRay)
  return { scene, tool, onToast, onCommit }
}

describe('Follow Me, an undo of something unrelated', () => {
  it('keeps the picked path', () => {
    const { scene, tool, onToast, onCommit } = harness()
    undo(scene, tool)
    expect(tool.capturingInput()).toBe(true)
    tool.onPointerDown(null, profileRay)
    tool.onPointerUp(null, profileRay)
    expect(onToast).not.toHaveBeenCalled()
    expect(onCommit).toHaveBeenCalledTimes(1)
  })

  it('keeps a drag under way, and its release commits', () => {
    const { scene, tool, onToast, onCommit } = harness()
    tool.onPointerDown(null, profileRay)
    undo(scene, tool)
    tool.onPointerMove(null, pathRay)
    tool.onPointerUp(null, pathRay) // half way along the path
    expect(onToast).not.toHaveBeenCalled()
    expect(onCommit).toHaveBeenCalledTimes(1)
    expect(scene.object_bounds(scene.object_ids()[0])[4]).toBeCloseTo(1.5, 5)
  })

  it('keeps the hovered profile for a typed length', () => {
    const { scene, tool, onCommit } = harness()
    tool.onPointerMove(null, profileRay)
    undo(scene, tool)
    for (const key of ['1', 'm', 'Enter']) tool.onKey({ key } as KeyboardEvent)
    expect(onCommit).toHaveBeenCalledTimes(1)
  })
})
