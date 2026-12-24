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

/** Every drafted segment as [from, to]. */
function segments(scene: WasmScene): number[][][] {
  return (scene.draft_add_segment as ReturnType<typeof vi.fn>).mock.calls.map((c) => [c.slice(1, 4), c.slice(4, 7)] as number[][])
}

// A minus on a retyped bulge is dropped, so the same arc is redrawn.
describe('ArcTool negative bulge retype', () => {
  it('flips the arc to the other side of the chord', () => {
    const scene = withHistory(makeScene())
    const { tool } = makeTool(scene)
    tool.onPointerDown(snapAt(0, 0), down(0, 0))
    tool.onPointerDown(snapAt(2, 0), down(2, 0))
    tool.onPointerMove(snapAt(1, 0.5), down(1, 0.5))
    tool.onPointerDown(snapAt(1, 0.5), down(1, 0.5))
    const from = segments(scene).length
    for (const k of ['-', '0', '.', '5', 'Enter']) tool.onKey(key(k))
    const ys = segments(scene).slice(from).flatMap(([p, q]) => [p[1], q[1]])
    expect(ys.length).toBeGreaterThan(0)
    expect(Math.min(...ys)).toBeCloseTo(-0.5, 2)
  })
})
