import { describe, it, expect, vi, beforeAll, afterAll } from 'vitest'
import * as THREE from 'three'
import { RectangleTool } from './RectangleTool'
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
  const tool = new RectangleTool(scene, new THREE.Group(), vi.fn(), onToast, vi.fn(), onMeasurement)
  return { tool, onToast, onMeasurement }
}

/** Every drafted segment as [from, to]. */
function segments(scene: WasmScene): number[][][] {
  return (scene.draft_add_segment as ReturnType<typeof vi.fn>).mock.calls.map((c) => [c.slice(1, 4), c.slice(4, 7)] as number[][])
}

// The second click commits the pointer size and discards the typed one.
describe('RectangleTool click while a size is typed', () => {
  it('commits the typed width and depth', () => {
    const scene = makeScene()
    const { tool } = makeTool(scene)
    tool.onPointerDown(snapAt(0, 0), down(0, 0))
    tool.onPointerMove(snapAt(1, 2), down(1, 2))
    for (const k of '3,5') tool.onKey(key(k))
    tool.onPointerDown(snapAt(1, 2), down(1, 2))
    const lengths = segments(scene).map(([p, q]) => Math.hypot(q[0] - p[0], q[1] - p[1]))
    expect(lengths).toEqual([3, 5, 3, 5])
  })
})
