/**
 * Shift holds the direction the cursor shows (`shiftHold.ts`): along or
 * square to a reference edge, in every tool that offers it.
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
import { RotateTool } from './RotateTool'
import type { ReferenceEdge } from './referenceEdge'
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
const ground = (x: number, y: number): Snap => ({ x, y, z: 0, kind: 'ground' })
const ws = (): WasmScene => new Scene() as unknown as WasmScene

/** A reference edge 30° off red. */
const DIR: [number, number, number] = [Math.cos(Math.PI / 6), Math.sin(Math.PI / 6), 0]
const EDGE: ReferenceEdge = { a: [5, 5, 0], b: [5 + DIR[0], 5 + DIR[1], 0], dir: DIR }
const SQUARE: [number, number, number] = [-DIR[1], DIR[0], 0]

/** `p` lies on the line through the origin along `d`. */
function expectOnLine(p: { x: number; y: number } | null, d: [number, number, number]): void {
  expect(p).not.toBeNull()
  expect(p!.x * d[1] - p!.y * d[0]).toBeCloseTo(0, 9)
}

const at = (d: [number, number, number], t: number, off = 0.003): [number, number] =>
  [d[0] * t - d[1] * off, d[1] * t + d[0] * off]

type DrawTool = Tool & {
  lastSnap: Snap | null
  setShiftHeld(held: boolean): void
}

const none = (): void => { /* no-op */ }
const DRAW: Array<[string, () => DrawTool]> = [
  ['Rectangle', () => new RectangleTool(ws(), new THREE.Group(), none, none, none)],
  ['Circle', () => new CircleTool(ws(), new THREE.Group(), none, none, none)],
  ['Polygon', () => new PolygonTool(ws(), new THREE.Group(), none, none, none)],
  ['Arc', () => new ArcTool(ws(), new THREE.Group(), none, none, none)],
]

describe.each(DRAW)('%s: Shift on a reference line', (_name, make) => {
  it.each([['parallel', DIR], ['perpendicular', SQUARE]] as const)('holds the %s line wherever the cursor goes', (kind, d) => {
    const tool = make()
    tool.onPointerDown(ground(0, 0), down(0, 0))
    tool.setReferenceEdge!(EDGE)
    const [x, y] = at(d, 2)
    tool.onPointerMove(ground(x, y), down(x, y))
    expect(tool.lastSnap?.kind).toBe(kind)

    tool.setShiftHeld(true)
    tool.onPointerMove(ground(1.7, -0.4), down(1.7, -0.4))
    expect(tool.lastSnap?.kind).toBe(kind)
    expectOnLine(tool.lastSnap, d)

    tool.setShiftHeld(false)
    tool.onPointerMove(ground(1.7, -0.4), down(1.7, -0.4))
    expect(tool.lastSnap?.kind).not.toBe(kind)
  })
})

describe('Line: Shift on a reference line', () => {
  it.each([['parallel', DIR], ['perpendicular', SQUARE]] as const)('locks the %s direction, not an axis', (kind, d) => {
    const scene = new Scene()
    const tool = new LineTool(scene as unknown as WasmScene, new THREE.Group(), none, none, none)
    tool.onPointerDown(ground(0, 0), down(0, 0))
    tool.setReferenceEdge(EDGE)
    const [x, y] = at(d, 2)
    tool.onPointerMove(ground(x, y), down(x, y))
    expect(tool.lastSnap?.kind).toBe(kind)

    tool.setShiftHeld(true)
    const lock = tool.snapConstraint(down(x, y))
    expect(lock?.lockAxis).toBeUndefined()
    expect(lock?.lockDirection?.[0]).toBeCloseTo(d[0] * Math.sign(d[0] * x), 9)
    expect(lock?.lockDirection?.[1]).toBeCloseTo(d[1] * Math.sign(d[0] * x), 9)

    // The engine's own word for a locked line is "on axis"; the chip keeps
    // naming the reference.
    tool.onPointerMove({ x: d[0], y: d[1], z: 0, kind: 'on-axis', direction: d }, down(d[0], d[1]))
    expect(tool.lastSnap?.kind).toBe(kind)

    // A typed length runs along the held direction.
    const committed: number[][] = []
    const begin = scene.draft_add_segment.bind(scene)
    vi.spyOn(scene, 'draft_add_segment').mockImplementation((...args) => {
      committed.push(args.slice(4) as number[])
      return begin(...args)
    })
    tool.onKey({ key: '3', preventDefault: none } as unknown as KeyboardEvent)
    tool.onKey({ key: 'Enter', preventDefault: none } as unknown as KeyboardEvent)
    expect(committed).toHaveLength(1)
    expectOnLine({ x: committed[0][0], y: committed[0][1] }, d)
    expect(Math.hypot(committed[0][0], committed[0][1])).toBeCloseTo(3, 9)

    tool.setShiftHeld(false)
    expect(tool.snapConstraint(down(x, y))?.lockDirection).toBeUndefined()
  })
})

describe('Rotate: Shift on the parallel angle', () => {
  it('holds the angle while Shift is down', () => {
    const scene = new Scene()
    const onMeasurement = vi.fn()
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    scene.sketch_add_segment(sketch, 0, 0, 0, 1, 0, 0)
    const tool = new RotateTool(scene as unknown as WasmScene, new THREE.Group(), null, [{ kind: 'sketch', id: sketch } as NodeRef], none, none, null, onMeasurement)
    const spot = (deg: number): [Snap, Ray] => {
      const a = (deg * Math.PI) / 180
      return [ground(Math.cos(a), Math.sin(a)), down(Math.cos(a), Math.sin(a))]
    }
    tool.onPointerMove(...spot(0))
    tool.onPointerDown(ground(0, 0), down(0, 0))
    tool.onPointerDown(...spot(0))
    tool.setReferenceEdge(EDGE)
    tool.onPointerMove(...spot(29))
    expect(onMeasurement).toHaveBeenLastCalledWith('Z 30.0°')

    // Both of the Viewport's dispatches for one press.
    tool.setShiftHeld(true)
    tool.onKey({ key: 'Shift', repeat: false, preventDefault: none } as unknown as KeyboardEvent)
    tool.onPointerMove(...spot(80))
    expect(onMeasurement).toHaveBeenLastCalledWith('Z 30.0°')

    tool.setShiftHeld(false)
    tool.onPointerMove(...spot(75))
    expect(onMeasurement).toHaveBeenLastCalledWith('Z 75.0°')
  })
})
