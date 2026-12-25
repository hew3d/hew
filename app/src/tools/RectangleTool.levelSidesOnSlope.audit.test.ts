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

// On a slope whose normal has X, Y and Z parts neither side is level.
describe('RectangleTool on a sloped face', () => {
  // Expected to fail: on a face sloped in two directions neither side is level. Changing
  // it alters what a working draw does, so it waits for the maintainer.
  it.fails('draws one pair of sides level', () => {
    const l = Math.hypot(0.5, 0.35, 0.79)
    const n: [number, number, number] = [0.5 / l, 0.35 / l, 0.79 / l]
    const scene = makeScene({ face: true, normal: n })
    const { tool } = makeTool(scene)
    // level direction (Z x n) and up-slope direction (n x level)
    const h = Math.hypot(n[0], n[1])
    const level = [-n[1] / h, n[0] / h, 0]
    const up = [n[1] * level[2] - n[2] * level[1], n[2] * level[0] - n[0] * level[2], n[0] * level[1] - n[1] * level[0]]
    const far = [0, 1, 2].map((i) => 2 * level[i] + up[i])
    tool.onPointerDown(snapAt(0, 0, 0, 'face'), down(0, 0))
    tool.onPointerDown(snapAt(far[0], far[1], far[2], 'endpoint'), down(far[0], far[1]))
    expect(segments(scene)).toHaveLength(4)
    const slopes = segments(scene).map(([p, q]) => Math.abs(q[2] - p[2]) / Math.hypot(q[0] - p[0], q[1] - p[1], q[2] - p[2]))
    expect(Math.min(...slopes)).toBeLessThan(1e-6)
  })
})
