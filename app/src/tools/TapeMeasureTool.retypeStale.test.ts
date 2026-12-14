/**
 * Fix round 4 (A3, A4, C2): Tape Measure's guide retype at the tool level,
 * against a stub scene whose `history_generation` is controllable (the
 * shared stub in TapeMeasureTool.test.ts pins it at 7n, so `stale` never
 * happens there). The stub mirrors the kernel: scene_undo and a successful
 * add_guide_line each move the generation.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { TapeMeasureTool } from './TapeMeasureTool'
import { describeEndedWindow, shiftableHistory } from '../test/endedWindowSuite'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const snap = (o: Partial<Snap> = {}): Snap => ({ x: 0, y: 0, z: 0, kind: 'ground', ...o })
const key = (k: string) => ({ key: k, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent
const typeAndEnter = (tool: TapeMeasureTool, buf: string): void => {
  for (const ch of buf) tool.onKey(key(ch))
  tool.onKey(key('Enter'))
}

function makeStub() {
  let gen = 7n
  let depth = 0
  const failAddCalls = new Set<number>() // 1-based add_guide_line call numbers that throw
  const adds: number[][] = []
  let addCalls = 0
  const scene = {
    edge_endpoints: vi.fn(() => new Float64Array([0, 0, 0, 2, 0, 0])),
    history_generation: vi.fn(() => gen),
    undo_depth: vi.fn(() => depth),
    scene_undo: vi.fn(() => { gen += 1n; depth -= 1; return { free() { /* no-op */ } } }),
    scene_redo: vi.fn(() => { gen += 1n; depth += 1; return { free() { /* no-op */ } } }),
    add_guide_line: vi.fn((...a: number[]) => {
      addCalls += 1
      if (failAddCalls.has(addCalls)) {
        gen += 1n // a refused add still churns history (so the engine takes the restore path, not redo)
        throw new Error('kernel refused')
      }
      adds.push(a)
      gen += 1n
      depth += 1
    }),
    add_guide_point: vi.fn(),
    pick_sketch: vi.fn(() => undefined),
    sketch_plane: vi.fn(() => undefined),
    pick_face: vi.fn(() => undefined),
    axes: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])),
  }
  return { scene, adds, failAddCalls, bump: () => { gen += 1n } }
}

function setup() {
  const stub = makeStub()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const onCommit = vi.fn()
  const tool = new TapeMeasureTool(
    stub.scene as unknown as WasmScene, new THREE.Group(), onCommit, onToast, onMeasurement, vi.fn(), vi.fn(), false,
  )
  const place = () => {
    tool.onPointerDown(snap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }), RAY)
    tool.onPointerMove(snap({ x: 1, y: 0.5, z: 0 }), RAY)
    tool.onPointerDown(snap({ x: 1, y: 0.5, z: 0 }), RAY)
  }
  const lastReadout = (): string => {
    const calls = onMeasurement.mock.calls
    return calls.length === 0 ? '' : String(calls[calls.length - 1][0])
  }
  return { ...stub, tool, onToast, onCommit, onMeasurement, place, lastReadout }
}

describe('TapeMeasureTool retype at the tool level (round 4)', () => {
  it('A4/C2 stale: another write came after the guide -> typed keys show red (RetypeEnded), no toast, no scene_undo, no new guide', () => {
    const s = setup()
    s.place()
    expect(s.adds).toHaveLength(1)
    s.bump() // a plugin or live write moved the history generation
    typeAndEnter(s.tool, '7')
    expect(s.onToast).not.toHaveBeenCalled()
    expect(s.scene.scene_undo).not.toHaveBeenCalled()
    expect(s.adds).toHaveLength(1)
    // The 7 is kept, shown blocked, with the tool's sentence (Enter changed nothing).
    expect(s.lastReadout()).toContain('7')
    expect(s.onMeasurement.mock.calls.at(-1)?.[1]?.blocked).toEqual({
      code: 'RetypeEnded',
      reason: 'Tape Measure already finished. Click to start again.',
    })
  })

  it('A3/C2 failed: the retype add is refused after scene_undo -> the old guide is restored and the readout is not the refused distance', () => {
    const s = setup()
    s.place()
    s.failAddCalls.add(2) // the retype's add; the restore (3rd call) succeeds
    typeAndEnter(s.tool, '7')
    expect(s.scene.scene_undo).toHaveBeenCalledTimes(1)
    // original + refused retype + restore of the original at y = 0.5
    expect(s.scene.add_guide_line).toHaveBeenCalledTimes(3)
    expect(s.adds).toHaveLength(2)
    expect(s.adds[1][1]).toBeCloseTo(0.5, 9)
    expect(s.onToast).toHaveBeenCalledWith(expect.stringContaining("Couldn't create guide line"))
    // Cleared, or reflecting the restored guide (0.5): never the refused 7.
    expect(s.lastReadout()).not.toContain('7')
    expect((s.tool as unknown as { typed: string }).typed).toBe('')
  })

  it('C2 closed: no armed window (the first add was refused) -> the retype is a plain add exactly once, no scene_undo', () => {
    const s = setup()
    s.failAddCalls.add(1)
    s.place()
    expect(s.onToast).toHaveBeenCalledWith(expect.stringContaining("Couldn't create guide line"))
    expect(s.adds).toHaveLength(0)
    typeAndEnter(s.tool, '2.5')
    expect(s.scene.scene_undo).not.toHaveBeenCalled()
    expect(s.scene.add_guide_line).toHaveBeenCalledTimes(2) // refused first + this one
    expect(s.adds).toHaveLength(1)
    expect(s.adds[0][1]).toBeCloseTo(2.5, 9)
  })
})

// The window that ended (lost-actions D35 to D41), on the shared table.
describeEndedWindow({
  name: 'Tape Measure',
  message: 'Tape Measure already finished. Click to start again.',
  retypeValue: '7',
  bufferKey: 'm',
  bufferText: '5m',
  make: () => {
    const s = setup()
    const shift = shiftableHistory(s.scene)
    s.place()
    s.onMeasurement.mockClear()
    return {
      tool: s.tool,
      onMeasurement: s.onMeasurement,
      onToast: s.onToast,
      onCommit: s.onCommit,
      foreignWrite: shift.foreignWrite,
      abortedWrite: shift.abortedWrite,
      undos: () => s.scene.scene_undo.mock.calls.length,
      press: () => s.tool.onPointerDown(snap({ x: 3, y: 3, z: 0 }), RAY),
    }
  },
})
