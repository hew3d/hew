/**
 * Fix round 4 (A2, C2): Protractor's angle retype at the tool level, against a
 * stub scene whose `history_generation` is controllable (the shared stub in
 * ProtractorTool.test.ts pins it at 7n, so `stale` never happens there). The
 * stub mirrors the kernel: scene_undo and a successful add_guide_line each
 * move the generation.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { ProtractorTool } from './ProtractorTool'
import { describeEndedWindow, shiftableHistory } from '../test/endedWindowSuite'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 0], direction: [0, 0, -1] }
const snap = (o: Partial<Snap> = {}): Snap => ({ x: 0, y: 0, z: 0, kind: 'ground', ...o })
const key = (k: string) => ({ key: k, repeat: false, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

function makeStub() {
  let gen = 7n
  let depth = 0
  const failAddCalls = new Set<number>()
  const adds: number[][] = []
  let addCalls = 0
  const scene = {
    face_normal: vi.fn(() => { throw new Error('not a live world-object face') }),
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
    axes: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])),
  }
  return { scene, adds, failAddCalls, bump: () => { gen += 1n } }
}

function setup() {
  const stub = makeStub()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const onCommit = vi.fn()
  const tool = new ProtractorTool(stub.scene as unknown as WasmScene, new THREE.Group(), onCommit, onToast, onMeasurement)
  const typeEnter = (s: string) => {
    for (const ch of s) tool.onKey(key(ch))
    tool.onKey(key('Enter'))
  }
  const commit = (deg: string) => {
    tool.onPointerDown(snap({ x: 0, y: 0, z: 0 }), RAY)
    tool.onPointerDown(snap({ x: 1, y: 0, z: 0 }), RAY)
    typeEnter(deg)
  }
  const lastReadout = (): string => {
    const calls = onMeasurement.mock.calls
    return calls.length === 0 ? '' : String(calls[calls.length - 1][0])
  }
  return { ...stub, tool, onToast, onCommit, onMeasurement, typeEnter, commit, lastReadout }
}

const deg = (a: number[]) => Math.atan2(a[4], a[3]) * (180 / Math.PI)

describe('ProtractorTool retype at the tool level (round 4)', () => {
  it('A2/C2 stale: another write came after the guide -> typed keys show red (RetypeEnded), no toast, no scene_undo, no new guide', () => {
    const s = setup()
    s.commit('30')
    expect(s.adds).toHaveLength(1)
    s.bump()
    s.typeEnter('45')
    expect(s.onToast).not.toHaveBeenCalled()
    expect(s.scene.scene_undo).not.toHaveBeenCalled()
    expect(s.adds).toHaveLength(1)
    expect(s.lastReadout()).toContain('45')
    expect(s.onMeasurement.mock.calls.at(-1)?.[1]?.blocked).toEqual({
      code: 'RetypeEnded',
      reason: 'Protractor already finished. Click to start again.',
    })
  })

  it('A2/C2 failed: the retype add is refused after scene_undo -> the 30 degree guide is restored and the readout is not the refused 45', () => {
    const s = setup()
    s.commit('30')
    s.failAddCalls.add(2)
    s.typeEnter('45')
    expect(s.scene.scene_undo).toHaveBeenCalledTimes(1)
    expect(s.scene.add_guide_line).toHaveBeenCalledTimes(3)
    expect(s.adds).toHaveLength(2)
    expect(deg(s.adds[1])).toBeCloseTo(30, 9)
    expect(s.onToast).toHaveBeenCalledWith(expect.stringContaining("Couldn't create guide line"))
    expect(s.lastReadout()).not.toContain('45')
    expect((s.tool as unknown as { typed: string }).typed).toBe('')
  })

  it('C2 closed: no armed window (the first add was refused) -> the retype is a plain add exactly once, no scene_undo', () => {
    const s = setup()
    s.failAddCalls.add(1)
    s.commit('30')
    expect(s.onToast).toHaveBeenCalledWith(expect.stringContaining("Couldn't create guide line"))
    expect(s.adds).toHaveLength(0)
    s.typeEnter('45')
    expect(s.scene.scene_undo).not.toHaveBeenCalled()
    expect(s.scene.add_guide_line).toHaveBeenCalledTimes(2)
    expect(s.adds).toHaveLength(1)
    expect(deg(s.adds[0])).toBeCloseTo(45, 9)
  })
})

// The window that ended (lost-actions D35 to D41), on the shared table. The
// angle buffer takes plain numbers only, so there is no letter to test.
describeEndedWindow({
  name: 'Protractor',
  message: 'Protractor already finished. Click to start again.',
  retypeValue: '45',
  bufferKey: null,
  bufferText: '45',
  make: () => {
    const s = setup()
    const shift = shiftableHistory(s.scene)
    s.commit('30')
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
