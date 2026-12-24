/**
 * A length typed before the profile click sweeps that length, as Enter does.
 * A length the kernel will not take falls back to the plain sweep.
 */
import { afterAll, beforeAll, describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { FollowMeTool } from './FollowMeTool'
import { getLengthUnit, setLengthUnit } from '../settings/units'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const prevUnit = getLengthUnit()
beforeAll(() => setLengthUnit('m'))
afterAll(() => setLengthUnit(prevUnit))

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }

function sweep(text: string, refuseLength: boolean) {
  const along = vi.fn((...args: unknown[]) => {
    if (refuseLength && args[4] !== undefined) throw new Error('DegeneratePath: too short')
    return 77n
  })
  const scene = {
    pick_sketch_edge: vi.fn(() => ({ sketch: () => 9n, edge: () => 1n, free: vi.fn() })),
    pick_face: vi.fn(() => undefined),
    pick_sketch_region: vi.fn(() => ({ sketch: () => 5n, region: () => 6n, free: vi.fn() })),
    sketch_edge_island: vi.fn(() => 5n),
    sketch_island_edges: vi.fn(() => new BigUint64Array([1n])),
    sketch_curve_edges: vi.fn(() => new BigUint64Array([])),
    sketch_edge_endpoints: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0])),
    node_parent: vi.fn(() => undefined),
    follow_me_along_edges: along,
  }
  const onToast = vi.fn()
  const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), onToast, vi.fn(), [])
  tool.onPointerDown(null, RAY)
  for (const key of text) tool.onKey({ key } as KeyboardEvent)
  tool.onPointerDown(null, RAY)
  tool.onPointerUp(null, RAY)
  return { along, onToast }
}

describe('FollowMeTool: a typed length and a profile click', () => {
  it('sweeps the typed length', () => {
    const { along } = sweep('0.5', false)
    expect(along).toHaveBeenCalledTimes(1)
    expect(along.mock.calls[0][4]).toBe(0.5)
  })

  it('sweeps the whole path, silently, when the length is refused', () => {
    const { along, onToast } = sweep('9', true)
    expect(along.mock.calls.map((c) => c[4])).toEqual([9, undefined])
    expect(onToast).not.toHaveBeenCalled()
  })
})
