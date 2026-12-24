/**
 * Dimension audit oracles (area E), fake scene.
 */
import { describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { DimensionTool } from './DimensionTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const snap = (o: Partial<Snap>): Snap => ({ x: 0, y: 0, z: 0, kind: 'ground', ...o })
const key = (k: string) => ({ key: k, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

function rig(extra: Record<string, unknown> = {}) {
  const linear: unknown[][] = []
  const scene = {
    pick_sketch: vi.fn(() => undefined),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    add_linear_dimension: vi.fn((...a: unknown[]) => { linear.push(a); return 1n }),
    add_radial_dimension: vi.fn(() => 2n),
    annotation_ids: vi.fn(() => new BigUint64Array()),
    ...extra,
  }
  const toast = vi.fn()
  const tool = new DimensionTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), toast, vi.fn())
  return { tool, toast, linear }
}

describe('Dimension plane lock', () => {
  // E14
  it('locks to the moved drawing red axis', () => {
    const s = Math.SQRT1_2
    const { tool, linear } = rig({ axes: vi.fn(() => new Float64Array([0, 0, 0, s, s, 0, -s, s, 0, 0, 0, 1])) })
    tool.onKey(key('ArrowRight'))
    tool.onPointerDown(snap({}), RAY)
    tool.onPointerDown(snap({ z: 1, kind: 'endpoint' }), RAY)
    const drag: Ray = { origin: [5, 2, 0.5], direction: [-1, 0, 0] }
    tool.onPointerMove(snap({ x: 1, y: 1, z: 0.5 }), drag)
    tool.onPointerDown(snap({ x: 1, y: 1, z: 0.5 }), drag)
    expect(linear.length).toBe(1)
    const plane = linear[0][7] as Float64Array
    // The plane's normal is the drawing's red axis (either sign).
    expect(Math.abs(plane[3] * s + plane[4] * s)).toBeCloseTo(1, 9)
  })
})

describe('Dimension second click on the same spot', () => {
  // E21
  it('on a shared centre of two circles does not trap the gesture', () => {
    const { tool, toast } = rig({
      sketch_curve_geom: vi.fn((_s: bigint, c: bigint) => new Float64Array([0, 0, 0, c === 9n ? 2 : 1])),
    })
    const centre = (curve: bigint) =>
      snap({ kind: 'center', sketch: 1n, sketchCurve: curve, elementKind: 'sketch-curve' })
    tool.onPointerDown(centre(9n), RAY)
    tool.onPointerDown(centre(10n), RAY)
    // The person now drags away and clicks, as for any dimension.
    tool.onPointerMove(snap({ x: 3, y: 3 }), RAY)
    tool.onPointerDown(snap({ x: 3, y: 3 }), RAY)
    expect(toast.mock.calls).toEqual([])
  })
})
