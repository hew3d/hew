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

// The sides stay on world X/Y although the drawing axes are rotated.
describe('RectangleTool with rotated drawing axes', () => {
  // Expected to fail: rectangle sides ignore rotated drawing axes. Changing them alters
  // what a working draw does, so it waits for the maintainer.
  it.fails('draws a ground rectangle whose sides follow the red and green axes', () => {
    const c = Math.cos(Math.PI / 6)
    const s = Math.sin(Math.PI / 6)
    const scene = makeScene()
    Object.assign(scene, { axes: () => new Float64Array([0, 0, 0, c, s, 0, -s, c, 0, 0, 0, 1]) })
    const { tool } = makeTool(scene)
    tool.onPointerDown(snapAt(0, 0), down(0, 0))
    tool.onPointerDown(snapAt(1, 3, 0, 'endpoint'), down(1, 3))
    expect(segments(scene)).toHaveLength(4)
    for (const [p, q] of segments(scene)) {
      const d = [q[0] - p[0], q[1] - p[1]]
      const len = Math.hypot(d[0], d[1])
      const alongRed = Math.abs(d[0] * c + d[1] * s) / len
      const alongGreen = Math.abs(-d[0] * s + d[1] * c) / len
      expect(Math.max(alongRed, alongGreen), `side ${d}`).toBeCloseTo(1, 6)
    }
  })
})
