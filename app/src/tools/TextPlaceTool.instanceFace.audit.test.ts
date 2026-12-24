/**
 * 3D Text on a face reached through an entered component instance must use
 * the face's plane as posed by that instance, not the definition's local one.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { TextPlaceTool, type TextPlacement } from './TextPlaceTool'
import { applyEditContext, computeEditContext } from '../viewport/Viewport'
import type { Scene as WasmScene } from '../wasm/loader'
import { down, makeBox } from './staleGesture.kit'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

const PLACEMENT: TextPlacement = {
  contours: [{ points: [[0, 0], [1, 0], [1, 1], [0, 1]], fill: true, glyphIndex: 0 }],
  scale: 0.1,
  depth: 0.05,
  name: 'T',
}

describe('3D Text inside an entered component instance', () => {
  it('starts its sketch on the posed face', () => {
    const scene = new Scene()
    const box = makeBox(scene)
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
    const instance = scene.instance_ids()[0]
    scene.transform_instance(instance, new Float64Array([2, 0, 0, 3, 0, 1, 0, 0, 0, 0, 1, 2]))

    const begin = vi.spyOn(scene, 'begin_sketch_on_plane')
    const tool = new TextPlaceTool(scene as unknown as WasmScene, new THREE.Group(), PLACEMENT, vi.fn(), vi.fn())
    applyEditContext(tool, computeEditContext(scene as unknown as WasmScene, [{ kind: 'instance', id: instance }]))
    tool.setFaceEligibility((_o, i) => i === instance)
    tool.onPointerDown(null, down(4, 0.5))

    expect(begin).toHaveBeenCalledTimes(1)
    const [x, y, z] = begin.mock.calls[0]
    // The posed top face is at z = 3 (the local one is z = 1).
    expect([x, y, z]).toEqual([4, 0.5, 3])
  })
})
