import { describe, it, expect, vi, beforeAll, afterAll } from 'vitest'
import * as THREE from 'three'
import { ArcTool } from './ArcTool'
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

/** The same scene with a history that records one step per draft, so the
 *  post-commit retype window arms. */
function withHistory(scene: WasmScene): WasmScene {
  const base = scene as unknown as Record<string, (...a: unknown[]) => unknown>
  let gen = 1n
  return {
    ...base,
    history_generation: vi.fn(() => gen),
    draft_end: vi.fn((...a: unknown[]) => { const r = base.draft_end(...a); gen += 1n; return r }),
    scene_undo: vi.fn(() => { gen += 1n; return { free: () => {} } }),
    scene_redo: vi.fn(() => { gen += 1n; return { free: () => {} } }),
  } as unknown as WasmScene
}

function makeTool(scene: WasmScene) {
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new ArcTool(scene, new THREE.Group(), vi.fn(), onToast, vi.fn(), onMeasurement)
  return { tool, onToast, onMeasurement }
}

// The hover replayed after Enter clears the refused-retype hint on a face.
describe('ArcTool refused bulge retype on a face', () => {
  it('leaves the hint showing after the replayed hover', () => {
    const scene = withHistory(makeScene({ face: true }))
    const { tool, onMeasurement } = makeTool(scene)
    const at = (x: number, y: number) => [snapAt(x, y, 0, 'face'), down(x, y)] as const
    tool.onPointerDown(...at(0, 0))
    tool.onPointerDown(...at(2, 0))
    tool.onPointerMove(...at(1, 0.5))
    tool.onPointerDown(...at(1, 0.5))
    tool.onKey(key('0'))
    tool.onKey(key('Enter'))
    expect(onMeasurement).toHaveBeenLastCalledWith(expect.stringContaining('bulge'))
    tool.onPointerMove(...at(1, 0.5))
    expect(onMeasurement).toHaveBeenLastCalledWith(expect.stringContaining('bulge'))
  })
})
