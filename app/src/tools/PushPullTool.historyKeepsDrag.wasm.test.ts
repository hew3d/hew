/**
 * An undo or redo while a Push/Pull drag is armed ends the drag only when the
 * thing it was started on is gone or has moved off its plane. Anything else
 * leaves the drag going, and its second click works.
 * Real compiled wasm module.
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

/** A square [lo,hi]^2 at height 0 on `sketch`, one undo step. */
function square(scene: Scene, sketch: bigint, lo: number, hi: number): void {
  const c: Array<[number, number]> = [[lo, lo], [hi, lo], [hi, hi], [lo, hi]]
  scene.sketch_begin_gesture(sketch)
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  scene.sketch_end_gesture(sketch)
}

const side = (z: number): Ray => ({ origin: [5.5, 0.5, z], direction: [-1, 0, 0] })

function harness(scene: Scene) {
  const onToast = vi.fn()
  const onCommit = vi.fn()
  const tool = new PushPullTool(scene as unknown as WasmScene, new THREE.Group(), onCommit, onToast)
  const finish = (z: number) => {
    tool.onPointerMove(on(0.5, 0.5, z), side(z))
    tool.onPointerDown(on(0.5, 0.5, z), side(z))
  }
  return { tool, onToast, onCommit, finish }
}

const move = (scene: Scene, box: bigint, x: number, z: number) =>
  scene.transform_object(box, new Float64Array([1, 0, 0, x, 0, 1, 0, 0, 0, 0, 1, z]))

describe('Push/Pull, an undo that leaves the dragged thing in place', () => {
  it('keeps a face drag when something else was undone', () => {
    const scene = new Scene()
    makeBox(scene)
    square(scene, scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1), 3, 4)
    const { tool, onToast, onCommit, finish } = harness(scene)
    click(tool, 0.5, 0.5)
    undo(scene, tool)
    expect(tool.capturingInput()).toBe(true)
    finish(1.5)
    expect(onToast.mock.calls).toEqual([])
    expect(onCommit).toHaveBeenCalledTimes(1)
  })

  it('keeps a region drag when another shape of the same sketch was undone', () => {
    const scene = new Scene()
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    square(scene, sketch, 0, 1)
    square(scene, sketch, 3, 4)
    const { tool, onToast, onCommit, finish } = harness(scene)
    click(tool, 0.5, 0.5, 0)
    undo(scene, tool)
    expect(tool.capturingInput()).toBe(true)
    finish(0.5)
    expect(onToast.mock.calls).toEqual([])
    expect(onCommit).toHaveBeenCalledTimes(1)
  })
})

describe('Push/Pull, an undo that takes the dragged thing away', () => {
  it('ends a drag on a face the undo moved off its plane', () => {
    const scene = new Scene()
    const box = makeBox(scene)
    move(scene, box, 0, 1)
    const { tool, onToast } = harness(scene)
    click(tool, 0.5, 0.5, 2)
    undo(scene, tool)
    expect(tool.capturingInput()).toBe(false)
    expect(onToast.mock.calls).toEqual([])
  })

  it('ends a drag on a face the undo moved out from under the anchor', () => {
    const scene = new Scene()
    const box = makeBox(scene)
    move(scene, box, 5, 0)
    const { tool } = harness(scene)
    click(tool, 5.5, 0.5, 1)
    undo(scene, tool)
    expect(tool.capturingInput()).toBe(false)
  })

  it('ends a region drag when the undo removed the region, not extruding the one around it', () => {
    const scene = new Scene()
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    square(scene, sketch, -2, 2)
    square(scene, sketch, 0, 1)
    const { tool, onToast, finish } = harness(scene)
    click(tool, 0.5, 0.5, 0)
    undo(scene, tool)
    expect(tool.capturingInput()).toBe(false)
    finish(0.5)
    expect(scene.object_ids()).toHaveLength(0)
    expect(onToast.mock.calls).toEqual([])
  })
})
