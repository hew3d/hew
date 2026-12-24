/**
 * Space with nothing typed must stay the global reset-to-Select. At the
 * profile stage Follow Me claims it, and it opens a typed entry instead.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { FollowMeTool } from './FollowMeTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }

const makeEdgePick = (sketch: bigint, edge: bigint) => ({ sketch: () => sketch, edge: () => edge, free: vi.fn() })
const makeRegionPick = (sketch: bigint, region: bigint) => ({ sketch: () => sketch, region: () => region, free: vi.fn() })

function dragPathScene(): WasmScene {
  return {
    pick_sketch_edge: vi.fn(() => makeEdgePick(9n, 1n)),
    pick_face: vi.fn(() => undefined),
    pick_sketch_region: vi.fn(() => makeRegionPick(20n, 21n)),
    sketch_edge_island: vi.fn(() => undefined),
    sketch_island_edges: vi.fn(() => new BigUint64Array([])),
    sketch_curve_edges: vi.fn(() => new BigUint64Array([])),
    sketch_edge_endpoints: vi.fn(() => new Float64Array([0, 0, 0, 4, 0, 0])),
    sketch_edge_curve: vi.fn(() => undefined),
    sketch_curve_geom: vi.fn(() => undefined),
    sketch_plane: vi.fn((s: bigint) =>
      s === 9n ? new Float64Array([0, 0, 0, 0, 0, 1]) : new Float64Array([0, 0, 0, 1, 0, 0]),
    ),
    region_boundary: vi.fn(() => new Float32Array([0, 0, 0, 0, 0.1, 0, 0.1, 0.1, 0])),
    node_parent: vi.fn(() => undefined),
    follow_me_along_edges: vi.fn(() => 77n),
    follow_me_around_face: vi.fn(() => 77n),
  } as unknown as WasmScene
}

describe('FollowMeTool: Space at the profile stage with nothing typed', () => {
  it('leaves Space to the host, so it selects the Select tool', () => {
    const tool = new FollowMeTool(dragPathScene(), new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), [])
    tool.onPointerDown(null, RAY) // pick path: pick-profile
    expect(tool.capturesKey('5')).toBe(true)
    expect(tool.capturesKey(' ')).toBe(false)
  })
})
