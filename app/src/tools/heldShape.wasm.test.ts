/**
 * Loft, Array along Path, Revolve and Shell across Undo and writes from
 * outside: a gesture whose picked shape changed ends; one that still holds
 * goes on.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { LoftTool } from './LoftTool'
import { PathArrayTool } from './PathArrayTool'
import { RevolveTool } from './RevolveTool'
import { ShellTool } from './ShellTool'
import { initKernel, key, makeBox } from './endOnRed.kit'
import type { Ray } from '../viewport/math'

beforeAll(initKernel)

const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })

function rect(scene: Scene, x: number, z: number): void {
  const sketch = scene.begin_sketch_on_plane(0, 0, z, 0, 0, 1)
  const c: Array<[number, number]> = [[x, 0], [x + 1, 0], [x + 1, 1], [x, 1]]
  scene.sketch_begin_gesture(sketch)
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], z, b[0], b[1], z)
  }
  scene.sketch_end_gesture(sketch)
}

function line(scene: Scene, y: number): void {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  scene.sketch_begin_gesture(sketch)
  scene.sketch_add_segment(sketch, 0, y, 0, 10, y, 0)
  scene.sketch_end_gesture(sketch)
}

function click(tool: { onPointerMove(s: null, r: Ray): void; onPointerDown(s: null, r: Ray): void }, ray: Ray): void {
  tool.onPointerMove(null, ray)
  tool.onPointerDown(null, ray)
}

type Hooks = { onHistoryChanged(): void; onDocumentChanged(): void }

function undo(scene: Scene, tool: Hooks): void {
  scene.scene_undo().free()
  tool.onHistoryChanged()
}

describe('Loft', () => {
  function setup(unrelated: boolean) {
    const scene = new Scene()
    rect(scene, 0, 0)
    rect(scene, 0, 1)
    if (unrelated) line(scene, 8)
    const tool = new LoftTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn())
    // The upper rectangle from above; the lower one from below.
    click(tool, down(0.5, 0.5))
    tool.onPointerUp()
    click(tool, { origin: [0.5, 0.5, -10], direction: [0, 0, 1] })
    tool.onPointerUp()
    return { scene, tool }
  }

  it('ends when Undo takes a picked shape apart', () => {
    const { scene, tool } = setup(false)
    expect(tool.hasArmedGesture()).toBe(true)
    undo(scene, tool)
    expect(tool.hasArmedGesture()).toBe(false)
  })

  it('goes on and commits when the Undo was elsewhere', () => {
    const { scene, tool } = setup(true)
    undo(scene, tool)
    expect(tool.hasArmedGesture()).toBe(true)
    key(tool, 'Enter')
    expect(scene.can_scene_undo()).toBe(true)
    expect(tool.hasArmedGesture()).toBe(false)
  })
})

describe('Array along Path', () => {
  function setup(unrelated: boolean) {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 1)
    line(scene, 4)
    if (unrelated) line(scene, 8)
    const onToast = vi.fn()
    const onCommit = vi.fn()
    const preview = new THREE.Group()
    const tool = new PathArrayTool(
      scene as unknown as WasmScene, preview, null, [{ kind: 'object', id: box }], onCommit, onToast,
    )
    click(tool, down(5, 4))
    return { scene, tool, preview, onToast, onCommit }
  }

  it('drops the path and its ghosts when Undo removes it', () => {
    const { scene, tool, preview, onToast, onCommit } = setup(false)
    expect(preview.children.length).toBeGreaterThan(0)
    undo(scene, tool)
    expect(preview.children).toHaveLength(0)
    expect(tool.hasArmedGesture()).toBe(false)
    key(tool, '3')
    key(tool, 'Enter')
    expect(onCommit).not.toHaveBeenCalled()
    expect(onToast).not.toHaveBeenCalled()
  })

  it('keeps the path when the Undo was elsewhere', () => {
    const { scene, tool, onCommit } = setup(true)
    undo(scene, tool)
    expect(tool.hasArmedGesture()).toBe(true)
    key(tool, '3')
    key(tool, 'Enter')
    expect(onCommit).toHaveBeenCalledTimes(1)
  })
})

describe('Revolve', () => {
  function setup(unrelated: boolean) {
    const scene = new Scene()
    rect(scene, 1, 0)
    if (unrelated) line(scene, 8)
    const tool = new RevolveTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn())
    click(tool, down(1.5, 0.5))
    return { scene, tool }
  }

  it('ends the axis stage when Undo takes the profile apart', () => {
    const { scene, tool } = setup(false)
    expect(tool.capturingInput()).toBe(true)
    undo(scene, tool)
    expect(tool.capturingInput()).toBe(false)
  })

  it('keeps the axis stage when the Undo was elsewhere', () => {
    const { scene, tool } = setup(true)
    undo(scene, tool)
    expect(tool.capturingInput()).toBe(true)
  })

  it('ends on an outside write that removes the profile', () => {
    const { scene, tool } = setup(false)
    scene.scene_undo().free()
    tool.onDocumentChanged()
    expect(tool.capturingInput()).toBe(false)
  })
})

describe('Shell', () => {
  function setup(unrelated: boolean) {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 2, 2, 1)
    if (unrelated) line(scene, 8)
    const onCommit = vi.fn()
    const preview = new THREE.Group()
    const tool = new ShellTool(scene as unknown as WasmScene, preview, [], onCommit, vi.fn())
    click(tool, down(1, 1))
    return { scene, box, tool, preview, onCommit }
  }

  it('ends when Undo removes the solid', () => {
    const { scene, tool, preview } = setup(false)
    expect(tool.hasArmedGesture()).toBe(true)
    undo(scene, tool)
    expect(tool.hasArmedGesture()).toBe(false)
    expect(preview.children.filter((c) => c.visible && c.type === 'Group')).toHaveLength(0)
  })

  it('keeps the open face and commits when the Undo was elsewhere', () => {
    const { scene, tool, onCommit } = setup(true)
    undo(scene, tool)
    expect(tool.hasArmedGesture()).toBe(true)
    key(tool, 'Enter')
    expect(onCommit).toHaveBeenCalledTimes(1)
  })

  it('ends on an outside write that moves the open face', () => {
    const { scene, box, tool } = setup(false)
    const hit = scene.pick_face(1, 1, 10, 0, 0, -1)!
    const face = hit.face()
    hit.free()
    scene.push_pull(box, face, 0.5).free()
    tool.onDocumentChanged()
    expect(tool.hasArmedGesture()).toBe(false)
  })
})
