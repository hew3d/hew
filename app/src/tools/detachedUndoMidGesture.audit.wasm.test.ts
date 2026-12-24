/**
 * With Detached on, a drawing needs only the plane. An undo that removes the
 * sketch a gesture started on leaves the gesture going on that plane.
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
import { click, undo } from './staleGesture.kit'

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

describe.each(['Rectangle', 'Circle', 'Polygon', 'Arc', 'Line'])('%s, Detached, undo of the drawing under a gesture', (name) => {
  it('keeps the gesture and commits it', () => {
    const scene = new Scene()
    const s = scene as unknown as WasmScene
    const plane = { origin: [0, 0, 3] as [number, number, number], normal: [0, 0, 1] as [number, number, number], u: [1, 0, 0] as [number, number, number], v: [0, 1, 0] as [number, number, number], ground: false }
    runDraft(s, { kind: 'plane', plane, instance: null }, 'Square', (d) =>
      addDraftLoop(s, d, [[0, 0, 3], [1, 0, 3], [1, 1, 3], [0, 1, 3]], null))
    const onToast = vi.fn()
    const tool = build(name, scene, onToast)
    ;(tool as { toggleDetached(): void }).toggleDetached()
    click(tool, 0.2, 0.2, 3)
    undo(scene, tool)
    expect(tool.capturingInput()).toBe(true)
    const before = scene.history_memory().undo_steps()
    click(tool, 0.7, 0.3, 3)
    if (name === 'Arc') click(tool, 0.5, 0.6, 3)
    expect(onToast.mock.calls).toEqual([])
    expect(scene.history_memory().undo_steps()).toBeGreaterThan(before)
  })
})
