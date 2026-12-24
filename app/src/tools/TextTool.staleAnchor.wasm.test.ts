/**
 * A leader anchored by the first click, then the anchor goes away (undo, or
 * another document loaded) before the second. The tool must not hand off an
 * anchor the kernel would refuse, or one that now names something else.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { TextTool, type PlacedLeader } from './TextTool'
import type { Scene as WasmScene } from '../wasm/loader'
import { down, load, makeBox, on, undo } from './staleGesture.kit'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

function harness() {
  const scene = new Scene()
  const box = makeBox(scene)
  const onPlace = vi.fn<(leader: PlacedLeader) => void>()
  const tool = new TextTool(new THREE.Group(), onPlace, scene as unknown as WasmScene)
  const anchor = () => tool.onPointerDown({ ...on(0.5, 0.5, 1), object: box }, down(0.5, 0.5))
  const place = () => tool.onPointerDown(on(2, 2, 0, 'ground'), down(2, 2))
  return { scene, box, tool, onPlace, anchor, place }
}

const SHIFT = [1, 0, 0, 3, 0, 1, 0, 0, 0, 0, 1, 0]

describe('Leader Text, the document changing between the two clicks', () => {
  it('ends the leader when undo removes the anchored object', () => {
    const { scene, tool, onPlace, anchor, place } = harness()
    anchor()
    undo(scene, tool)
    expect(scene.object_ids()).toHaveLength(0)
    expect(tool.capturingInput()).toBe(false)
    place()
    expect(onPlace).not.toHaveBeenCalled()
  })

  it('ends the leader when undo moves the anchored object out from under the point', () => {
    const { scene, box, tool, onPlace, anchor, place } = harness()
    scene.transform_object(box, new Float64Array(SHIFT))
    anchor()
    undo(scene, tool)
    expect(tool.capturingInput()).toBe(false)
    place()
    expect(onPlace).not.toHaveBeenCalled()
  })

  it('keeps the leader through an undo that leaves the anchor alone', () => {
    const { scene, tool, onPlace, anchor, place } = harness()
    scene.begin_sketch_on_plane(0, 0, 5, 0, 0, 1)
    const other = makeBox(scene, 2)
    scene.transform_object(other, new Float64Array(SHIFT))
    anchor()
    undo(scene, tool)
    place()
    expect(onPlace).toHaveBeenCalledTimes(1)
  })

  it('ends the leader when another document is loaded', () => {
    const { scene, tool, onPlace, anchor, place } = harness()
    const other = new Scene()
    makeBox(other, 2)
    anchor()
    load(scene, other.save(), tool)
    expect(tool.capturingInput()).toBe(false)
    place()
    expect(onPlace).not.toHaveBeenCalled()
  })
})
