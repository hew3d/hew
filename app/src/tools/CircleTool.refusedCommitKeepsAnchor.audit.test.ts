import { describe, it, expect, vi, beforeAll, afterAll } from 'vitest'
import * as THREE from 'three'
import { CircleTool } from './CircleTool'
import { draftMock } from './draftMock'
import type { Snap } from './types'
import { setLengthUnit, getLengthUnit } from '../settings/units'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const prevUnit = getLengthUnit()
beforeAll(() => setLengthUnit('m'))
afterAll(() => setLengthUnit(prevUnit))

const down = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const snapAt = (x: number, y: number, z = 0, kind: Snap['kind'] = 'ground'): Snap => ({ x, y, z, kind })
const key = (k: string): KeyboardEvent => ({ key: k, repeat: false, preventDefault: () => {} }) as unknown as KeyboardEvent

function makeScene(opts: { face?: boolean; normal?: [number, number, number]; faceZ?: number; refuse?: boolean } = {}): WasmScene {
  const n = opts.normal ?? [0, 0, 1]
  const z = opts.faceZ ?? 0
  const pick = () => ({ object: () => 7n, face: () => 3n, depth: () => 1, instance: () => undefined, free: () => {} })
  return {
    history_generation: vi.fn(() => 1n),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    ...draftMock({ failSegmentAt: () => (opts.refuse ? new Error('PathNotSimple: edges cross') : null) }).members,
    pick_face: vi.fn(() => (opts.face ? pick() : undefined)),
    pick_sketch: vi.fn(() => undefined),
    node_parent: vi.fn(() => undefined),
    face_normal: vi.fn(() => new Float64Array(n)),
    face_plane: vi.fn(() => new Float64Array([0, 0, z, ...n])),
  } as unknown as WasmScene
}

function makeTool(scene: WasmScene) {
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new CircleTool(scene, new THREE.Group(), vi.fn(), onToast, vi.fn(), onMeasurement)
  return { tool, onToast, onMeasurement }
}

// The stage goes idle before the commit, so a refusal loses the anchor and
// the typed size.
describe('CircleTool with a refused commit', () => {
  it('keeps the gesture anchored after a refused typed size', () => {
    const { tool, onToast } = makeTool(makeScene({ refuse: true }))
    tool.onPointerDown(snapAt(0, 0), down(0, 0))
    tool.onPointerMove(snapAt(1, 2), down(1, 2))
    for (const k of '3') tool.onKey(key(k))
    tool.onKey(key('Enter'))
    expect(onToast).toHaveBeenCalled() // the kernel refused
    expect(tool.capturingInput()).toBe(true)
  })
})

describe('CircleTool: a typed size a click refused', () => {
  it('is replaced by the next digit', () => {
    const { tool, onMeasurement } = makeTool(makeScene({ refuse: true }))
    tool.onPointerDown(snapAt(0, 0), down(0, 0))
    tool.onPointerMove(snapAt(1, 2), down(1, 2))
    tool.onKey(key('3'))
    tool.onPointerDown(snapAt(1, 2), down(1, 2))
    tool.onKey(key('4'))
    expect(onMeasurement.mock.calls.at(-1)?.[0]).toBe('4 m')
  })
})
