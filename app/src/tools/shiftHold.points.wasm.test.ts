/**
 * Shift holds the direction from the gesture's anchor to whatever the cursor
 * has snapped to (`shiftHold.ts`), off the axes too; a free cursor still
 * takes the dominant axis.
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
import { MoveTool } from './MoveTool'
import { PolygonTool } from './PolygonTool'
import { RectangleTool } from './RectangleTool'
import { RotateTool } from './RotateTool'
import { TapeMeasureTool } from './TapeMeasureTool'
import type { Snap, Tool } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { NodeRef } from '../panels/treeModel'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

const down = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const snapAt = (x: number, y: number, kind: string): Snap => ({ x, y, z: 0, kind })
type Running = 'on-edge' | 'midpoint' | 'tangent' | 'on-guide' | 'endpoint' | 'from-point' | 'intersection'
const none = (): void => { /* no-op */ }
const ws = (): WasmScene => new Scene() as unknown as WasmScene

/** 3-4-5: a direction on no axis. */
const DIR = [0.8, 0.6] as const

/** A scene with a drawn line from `a` to `b`, and the snap of `kind` at
 *  (1.6, 1.2) that names it. */
function running(kind: Running, a: [number, number] = [0, 0], b: [number, number] = [4, 3]): { scene: WasmScene; snap: Snap } {
  const scene = new Scene()
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const added = scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  const element = added.new_edges()[0]
  added.free()
  const snap: Snap = kind === 'on-guide'
    ? { ...snapAt(1.6, 1.2, kind), direction: [DIR[0], DIR[1], 0] }
    : { ...snapAt(1.6, 1.2, kind), sketch, element, elementKind: 'sketch-edge' }
  return { scene: scene as unknown as WasmScene, snap }
}

describe.each<Running>(['on-edge', 'midpoint', 'tangent', 'on-guide', 'endpoint', 'from-point', 'intersection'])('Shift on a %s snap off the axes', (kind) => {
  it('Line locks the direction to the point, until release', () => {
    const { scene, snap } = running(kind)
    const tool = new LineTool(scene, new THREE.Group(), none, none, none)
    tool.onPointerDown(snapAt(0, 0, 'ground'), down(0, 0))
    tool.onPointerMove(snap, down(1.6, 1.2))
    tool.setShiftHeld(true)
    const lock = tool.snapConstraint(down(1.6, 1.2))
    expect(lock?.lockAxis).toBeUndefined()
    expect(lock?.lockDirection?.[0]).toBeCloseTo(DIR[0], 9)
    expect(lock?.lockDirection?.[1]).toBeCloseTo(DIR[1], 9)
    tool.setShiftHeld(false)
    expect(tool.snapConstraint(down(1.6, 1.2))?.lockDirection).toBeUndefined()
  })

  it('Move locks the direction to the point', () => {
    const { scene, snap } = running(kind)
    const tool = new MoveTool(scene, new THREE.Group(), null, [], vi.fn(), vi.fn())
    tool.setSelection([{ kind: 'sketch', id: snap.sketch ?? 1n } as NodeRef])
    tool.onPointerDown(snapAt(0, 0, 'ground'), down(0, 0))
    tool.onPointerMove(snap, down(1.6, 1.2))
    tool.setShiftHeld(true)
    const lock = tool.snapConstraint()
    expect(lock?.lockAxis).toBeUndefined()
    expect(lock?.lockDirection?.[0]).toBeCloseTo(DIR[0], 9)
    expect(lock?.lockDirection?.[1]).toBeCloseTo(DIR[1], 9)
  })

  it('Tape Measure measures along the direction to the point', () => {
    const readout = vi.fn()
    const { scene, snap } = running(kind)
    const tool = new TapeMeasureTool(scene, new THREE.Group(), none, none, readout)
    tool.onPointerDown(snapAt(0, 0, 'ground'), down(0, 0))
    tool.onPointerMove(snap, down(1.6, 1.2))
    tool.setShiftHeld(true)
    const lock = tool.snapConstraint(down(1.6, 1.2))
    expect(lock?.lockAxis).toBeUndefined()
    expect(lock?.lockDirection?.[0]).toBeCloseTo(DIR[0], 9)
    // A free station reads along the held line: 10 m out on it.
    tool.onPointerMove(snapAt(8, 6, 'on-axis'), down(8, 6))
    expect(readout.mock.lastCall?.[0]).toMatch(/^10(\.0+)? m/)
  })

  it.each([
    ['Rectangle', (sc: WasmScene) => new RectangleTool(sc, new THREE.Group(), none, none, none)],
    ['Circle', (sc: WasmScene) => new CircleTool(sc, new THREE.Group(), none, none, none)],
    ['Polygon', (sc: WasmScene) => new PolygonTool(sc, new THREE.Group(), none, none, none)],
    ['Arc', (sc: WasmScene) => new ArcTool(sc, new THREE.Group(), none, none, none)],
  ] as Array<[string, (sc: WasmScene) => Tool & { lastSnap: Snap | null; setShiftHeld(held: boolean): void }]>)('%s holds the line to the point', (_name, make) => {
    const { scene, snap } = running(kind)
    const tool = make(scene)
    tool.onPointerDown(snapAt(0, 0, 'ground'), down(0, 0))
    tool.onPointerMove(snap, down(1.6, 1.2))
    tool.setShiftHeld(true)
    tool.onPointerMove(snapAt(2, -0.5, 'ground'), down(2, -0.5))
    const s = tool.lastSnap!
    expect(s.x * DIR[1] - s.y * DIR[0]).toBeCloseTo(0, 9)
  })
})

describe('Shift with nothing to snap to', () => {
  it.each(['ground', 'plane', 'on-face'])('takes the dominant axis on a %s cursor', (kind) => {
    const tool = new LineTool(ws(), new THREE.Group(), none, none, none)
    tool.onPointerDown(snapAt(0, 0, 'ground'), down(0, 0))
    tool.onPointerMove(snapAt(1.6, 1.2, kind), down(1.6, 1.2))
    tool.setShiftHeld(true)
    expect(tool.snapConstraint(down(1.6, 1.2))?.lockAxis).toBe(0)
  })
})

describe.each(['endpoint', 'midpoint', 'on-edge', 'intersection'])('Rotate, Shift on a %s snap', (kind) => {
  it('holds the angle of the sweep, until release', () => {
    const readout = vi.fn()
    const scene = new Scene()
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    scene.sketch_add_segment(sketch, 0, 0, 0, 1, 0, 0)
    const tool = new RotateTool(scene as unknown as WasmScene, new THREE.Group(), null, [], vi.fn(), vi.fn(), null, readout)
    tool.setSelection([{ kind: 'sketch', id: sketch } as NodeRef])
    tool.onPointerDown(snapAt(0, 0, 'ground'), down(0, 0))
    tool.onPointerDown(snapAt(1, 0, 'ground'), down(1, 0))
    tool.onPointerMove(snapAt(1.6, 1.2, kind), down(1.6, 1.2))
    const held = readout.mock.lastCall?.[0]
    // Either order of the two calls a press makes.
    tool.onKey({ key: 'Shift', repeat: false, preventDefault: none } as unknown as KeyboardEvent)
    tool.setShiftHeld(true)
    expect(tool.shiftLockEngaged()).toBe(true)
    tool.onPointerMove(snapAt(0, 2, 'ground'), down(0, 2))
    expect(readout.mock.lastCall?.[0]).toBe(held)
    tool.setShiftHeld(false)
    tool.onPointerMove(snapAt(0, 2, 'ground'), down(0, 2))
    expect(readout.mock.lastCall?.[0]).not.toBe(held)
  })
})
