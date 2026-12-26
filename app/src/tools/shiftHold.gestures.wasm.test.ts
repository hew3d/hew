/**
 * What a Shift hold does around the edges of a gesture (`shiftHold.ts`): a
 * new gesture, a change of plane or axis, a clicked point, a key autorepeat.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { ArcTool } from './ArcTool'
import { CircleTool } from './CircleTool'
import { isFreePick } from './displayedValue'
import { LineTool } from './LineTool'
import { PolygonTool } from './PolygonTool'
import { ProtractorTool } from './ProtractorTool'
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
const snapAt = (x: number, y: number, kind: string, z = 0): Snap => ({ x, y, z, kind })
const none = (): void => { /* no-op */ }
const ws = (): WasmScene => new Scene() as unknown as WasmScene
const key = (k: string, extra: Partial<KeyboardEvent> = {}): KeyboardEvent =>
  ({ key: k, repeat: false, preventDefault: none, ...extra }) as unknown as KeyboardEvent

type DrawTool = Tool & {
  lastSnap: Snap | null
  setShiftHeld(held: boolean): void
  shiftLockEngaged(): boolean
}
const DRAW: Array<[string, () => DrawTool]> = [
  ['Rectangle', () => new RectangleTool(ws(), new THREE.Group(), none, none, none)],
  ['Circle', () => new CircleTool(ws(), new THREE.Group(), none, none, none)],
  ['Polygon', () => new PolygonTool(ws(), new THREE.Group(), none, none, none)],
  ['Arc', () => new ArcTool(ws(), new THREE.Group(), none, none, none)],
]

describe.each(DRAW)('%s', (_name, make) => {
  /** First point on the ground, direction shown toward a corner, Shift. */
  const held = (): DrawTool => {
    const tool = make()
    tool.onPointerDown(snapAt(0, 0, 'ground'), down(0, 0))
    tool.onPointerMove(snapAt(1.6, 1.2, 'endpoint'), down(1.6, 1.2))
    tool.setShiftHeld(true)
    return tool
  }

  it('drops a hold that lies outside the newly chosen plane', () => {
    const tool = held()
    tool.onKey(key('ArrowRight'))
    expect(tool.shiftLockEngaged()).toBe(false)
    tool.setShiftHeld(true) // autorepeat, before any move
    expect(tool.shiftLockEngaged()).toBe(false)
  })

  it('does not carry a shown direction into the next gesture from the same point', () => {
    const tool = make()
    tool.onPointerDown(snapAt(0, 0, 'ground'), down(0, 0))
    tool.onPointerMove(snapAt(1.6, 1.2, 'endpoint'), down(1.6, 1.2))
    tool.cancel()
    tool.onPointerDown(snapAt(0, 0, 'ground'), down(0, 0))
    tool.setShiftHeld(true)
    expect(tool.shiftLockEngaged()).toBe(false)
  })

  it('takes a corner clicked off the held line as a hard pick', () => {
    const tool = held()
    tool.onPointerMove(snapAt(2, 0, 'endpoint'), down(2, 0))
    expect(isFreePick(tool.lastSnap, [0, 0, 0])).toBe(false)
  })

  it('holds the line to a point on an axis that misses the anchor', () => {
    const tool = make()
    tool.onPointerDown(snapAt(0, 2, 'ground'), down(0, 2))
    tool.onPointerMove({ ...snapAt(3, 0, 'on-axis'), direction: [1, 0, 0] }, down(3, 0))
    tool.setShiftHeld(true)
    tool.onPointerMove(snapAt(1, 1, 'ground'), down(1, 1))
    const s = tool.lastSnap!
    // On the line from (0, 2) to (3, 0).
    expect(2 * s.x + 3 * s.y - 6).toBeCloseTo(0, 9)
  })
})

describe('Line', () => {
  it('locks to a point on an axis that misses the anchor', () => {
    const tool = new LineTool(ws(), new THREE.Group(), none, none, none)
    tool.onPointerDown(snapAt(0, 2, 'ground'), down(0, 2))
    tool.onPointerMove({ ...snapAt(3, 0, 'on-axis'), direction: [1, 0, 0] }, down(3, 0))
    tool.setShiftHeld(true)
    const lock = tool.snapConstraint(down(3, 0))
    expect(lock?.lockDirection?.[0]).toBeCloseTo(3 / Math.hypot(3, 2), 9)
    expect(lock?.lockDirection?.[1]).toBeCloseTo(-2 / Math.hypot(3, 2), 9)
  })

  it('blocks a held direction seen end-on, as an arrow lock does', () => {
    const tool = new LineTool(ws(), new THREE.Group(), none, none, none)
    tool.onPointerDown(snapAt(0, 0, 'ground'), down(0, 0))
    tool.onPointerMove(snapAt(1.6, 1.2, 'endpoint'), down(1.6, 1.2))
    tool.setShiftHeld(true)
    tool.onPointerMove(snapAt(0, 0, 'on-axis'), { origin: [8.6, 5.2, 0], direction: [-0.8, -0.6, 0] })
    expect(tool.blockedReason()).not.toBeNull()
  })
})

describe('Tape Measure', () => {
  it('does not lock the direction of an earlier measurement from the same point', () => {
    const tool = new TapeMeasureTool(ws(), new THREE.Group(), none, none, none)
    tool.onPointerDown(snapAt(0, 0, 'endpoint'), down(0, 0))
    tool.onPointerMove(snapAt(1.6, 1.2, 'endpoint'), down(1.6, 1.2))
    tool.onPointerDown(snapAt(1.6, 1.2, 'endpoint'), down(1.6, 1.2))
    tool.onPointerDown(snapAt(0, 0, 'endpoint'), down(0, 0))
    tool.setShiftHeld(true)
    expect(tool.snapConstraint(down(0, 0))?.lockDirection).toBeUndefined()
  })
})

describe('Arc chord straight over its first end', () => {
  const start = () => {
    const tool = new ArcTool(ws(), new THREE.Group(), none, none, none)
    tool.onPointerDown(snapAt(0, 0, 'ground'), down(0, 0))
    tool.onPointerMove(snapAt(1.6, 1.2, 'endpoint'), down(1.6, 1.2))
    return tool
  }

  it('holds the vertical it shows', () => {
    const tool = start()
    tool.onPointerMove(snapAt(0, 0, 'endpoint', 2), down(0, 0))
    tool.setShiftHeld(true)
    tool.onPointerMove(snapAt(3, 1, 'endpoint', 1), down(3, 1))
    expect([tool.lastSnap?.x, tool.lastSnap?.y, tool.lastSnap?.z]).toEqual([0, 0, 1])
    // A free cursor still runs up and down the held line.
    tool.onPointerMove(snapAt(3, 0, 'ground'), { origin: [3, 0, 3], direction: [-1, 0, 0] })
    expect(tool.lastSnap?.z).toBeCloseTo(3, 9)
  })

  it('keeps a hold taken elsewhere', () => {
    const tool = start()
    tool.setShiftHeld(true)
    tool.onPointerMove(snapAt(0, 0, 'endpoint', 2), down(0, 0))
    expect(tool.lastSnap?.z).toBe(0)
  })
})

function rotate() {
  const readout = vi.fn()
  const scene = new Scene()
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  scene.sketch_add_segment(sketch, 0, 0, 0, 1, 0, 0)
  const tool = new RotateTool(scene as unknown as WasmScene, new THREE.Group(), null, [], vi.fn(), vi.fn(), null, readout)
  tool.setSelection([{ kind: 'sketch', id: sketch } as NodeRef])
  tool.onPointerDown(snapAt(0, 0, 'ground'), down(0, 0))
  tool.onPointerDown(snapAt(1, 0, 'ground'), down(1, 0))
  const move = (x: number, y: number, kind: string) => tool.onPointerMove(snapAt(x, y, kind), down(x, y))
  const shown = () => readout.mock.lastCall?.[0] as string
  /** The host's two calls for one Shift keydown. */
  const shift = (repeat = false) => {
    tool.setShiftHeld(true)
    tool.onKey(key('Shift', { repeat }))
  }
  return { tool, move, shown, shift }
}

describe('Rotate', () => {
  it('does not freeze the angle on autorepeat of the press that locked the axis', () => {
    const { move, shown, shift } = rotate()
    move(1.6, 1.2, 'ground')
    shift()
    move(1.6, 1.2, 'endpoint')
    shift(true)
    const at = shown()
    move(0, 2, 'ground')
    expect(shown()).not.toBe(at)
  })

  it('drops a held angle when an arrow changes the axis', () => {
    const { tool, move, shown, shift } = rotate()
    move(1.6, 1.2, 'endpoint')
    shift()
    const at = shown()
    tool.onKey(key('ArrowUp'))
    shift(true)
    move(0, 2, 'ground')
    expect(shown()).not.toBe(at)
  })

  it('keeps the axis lock and reads digits when Shift is pressed again to type', () => {
    const { tool, move, shown, shift } = rotate()
    move(1.6, 1.2, 'ground')
    shift()
    tool.setShiftHeld(false)
    shift()
    expect(tool.shiftLockEngaged()).toBe(true)
    tool.onKey(key('4', { shiftKey: true }))
    expect(shown()).toContain('4')
    expect((tool as unknown as { lockedNormal: unknown }).lockedNormal).not.toBeNull()
    expect(tool.shiftLockEngaged()).toBe(true)
  })
})

describe('Protractor', () => {
  it.each(['endpoint', 'ground'])('holds the swept angle on a %s cursor until release', (kind) => {
    const readout = vi.fn()
    const tool = new ProtractorTool(ws(), new THREE.Group(), vi.fn(), vi.fn(), readout)
    tool.onPointerDown(snapAt(0, 0, 'ground'), down(0, 0))
    tool.onPointerDown(snapAt(1, 0, 'ground'), down(1, 0))
    tool.onPointerMove(snapAt(1.6, 1.2, kind), down(1.6, 1.2))
    const at = readout.mock.lastCall?.[0]
    tool.setShiftHeld(true)
    tool.onKey(key('Shift'))
    expect(tool.shiftLockEngaged()).toBe(true)
    tool.onPointerMove(snapAt(-1, 2, 'ground'), down(-1, 2))
    expect(readout.mock.lastCall?.[0]).toBe(at)
    tool.setShiftHeld(false)
    tool.onPointerMove(snapAt(-1, 2, 'ground'), down(-1, 2))
    expect(readout.mock.lastCall?.[0]).not.toBe(at)
  })
})
