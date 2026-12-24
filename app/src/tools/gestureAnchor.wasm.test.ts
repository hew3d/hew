/**
 * An undo under an armed draw gesture ends it only when its face or sketch is
 * gone or has moved. Real compiled wasm module.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { ArcTool } from './ArcTool'
import { CircleTool } from './CircleTool'
import { LineTool } from './LineTool'
import { PolygonTool } from './PolygonTool'
import { RectangleTool } from './RectangleTool'
import type { Scene as WasmScene } from '../wasm/loader'
import { addDraftLoop, runDraft } from './draftCommit'
import { click, makeBox, on, undo } from './staleGesture.kit'

beforeAll(async () => {
  const here = fileURLToPath(new URL('.', import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
})

function build(name: string, scene: Scene, onToast: (m: string) => void) {
  const s = scene as unknown as WasmScene
  const g = new THREE.Group()
  switch (name) {
    case 'Rectangle': return new RectangleTool(s, g, vi.fn(), onToast, vi.fn(), vi.fn())
    case 'Circle': return new CircleTool(s, g, vi.fn(), onToast, vi.fn(), vi.fn())
    case 'Polygon': return new PolygonTool(s, g, vi.fn(), onToast, vi.fn(), vi.fn(), vi.fn())
    case 'Arc': return new ArcTool(s, g, vi.fn(), onToast, vi.fn(), vi.fn())
    default: return new LineTool(s, g, vi.fn(), onToast, vi.fn(), vi.fn())
  }
}

/** A closed square drawn on the level plane at `z`, one history step. */
function square(scene: Scene, x: number, z: number): bigint {
  const plane = { origin: [0, 0, z] as [number, number, number], normal: [0, 0, 1] as [number, number, number], u: [1, 0, 0] as [number, number, number], v: [0, 1, 0] as [number, number, number], ground: false }
  const { report } = runDraft(scene as unknown as WasmScene, { kind: 'plane', plane, instance: null }, 'Square', (d) =>
    addDraftLoop(scene as unknown as WasmScene, d, [[x, 0, z], [x + 1, 0, z], [x + 1, 1, z], [x, 1, z]], null))
  return report.sketches[0]
}

describe.each(['Rectangle', 'Circle', 'Polygon', 'Arc', 'Line'])('%s, an undo while a gesture is armed', (name) => {
  it('keeps a face gesture when the undo left the face alone', () => {
    const scene = new Scene()
    makeBox(scene)
    square(scene, 5, 0)
    const onToast = vi.fn()
    const tool = build(name, scene, onToast)
    click(tool, 0.2, 0.2)
    undo(scene, tool)
    expect(tool.capturingInput()).toBe(true)
    const before = scene.history_memory().undo_steps()
    click(tool, 0.7, 0.3)
    if (name === 'Arc') click(tool, 0.5, 0.6)
    expect(onToast.mock.calls).toEqual([])
    expect(scene.history_memory().undo_steps()).toBeGreaterThan(before)
  })

  it('ends a face gesture when the undo moved the face', () => {
    const scene = new Scene()
    const object = makeBox(scene)
    const top = scene.pick_face(0.5, 0.5, 10, 0, 0, -1)!
    scene.push_pull(object, top.face(), 1)
    const onToast = vi.fn()
    const tool = build(name, scene, onToast)
    click(tool, 0.2, 0.2, 2)
    undo(scene, tool)
    expect(scene.object_ids()).toHaveLength(1)
    expect(tool.capturingInput()).toBe(false)
    click(tool, 0.7, 0.3, 1)
    expect(onToast.mock.calls).toEqual([])
  })

  it('ends a gesture on a hovered drawing when the undo removed the drawing', () => {
    const scene = new Scene()
    const sketch = square(scene, 0, 3)
    const onToast = vi.fn()
    const tool = build(name, scene, onToast)
    click(tool, 0.2, 0.2, 3)
    const stage = (tool as unknown as { planeStage: { target?: { kind: string; handle?: bigint } } }).planeStage
    expect(stage.target).toMatchObject({ kind: 'existing', handle: sketch })
    undo(scene, tool)
    expect(tool.capturingInput()).toBe(false)
    expect(onToast.mock.calls).toEqual([])
  })

  it('keeps a ground gesture whatever the undo removed', () => {
    const scene = new Scene()
    makeBox(scene)
    const tool = build(name, scene, vi.fn())
    const ray = { origin: [5, 5, 10] as [number, number, number], direction: [0, 0, -1] as [number, number, number] }
    tool.onPointerMove(on(5, 5, 0), ray)
    tool.onPointerDown(on(5, 5, 0), ray)
    expect(tool.capturingInput()).toBe(true)
    undo(scene, tool)
    expect(tool.capturingInput()).toBe(true)
  })
})
