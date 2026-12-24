/**
 * A press retires the profile's outline and badge but keeps the remembered
 * hover key, so after Escape or a refused release, hovering the same profile
 * draws nothing.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { FollowMeTool } from './FollowMeTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { cueColors } from './FollowMeTool'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const key = (k: string) => ({ key: k, ctrlKey: false, metaKey: false }) as KeyboardEvent
const typeText = (tool: FollowMeTool, text: string) => { for (const c of text) tool.onKey(key(c)) }
const EDGES = [1n, 2n, 3n, 4n, 5n, 6n, 7n, 8n]
const RIM = EDGES.map((_, k) => {
  const a = (k * 2 * Math.PI) / EDGES.length
  return [Math.cos(a), Math.sin(a), 0] as const
})

/** A closed circular path and a radial profile region that starts cleanly. */
function circleScene(commitError?: string): WasmScene {
  const follow = () => {
    if (commitError !== undefined) throw new Error(commitError)
    return 77n
  }
  return {
    pick_sketch_edge: vi.fn(() => ({ sketch: () => 9n, edge: () => 1n, free: vi.fn() })),
    pick_face: vi.fn(() => undefined),
    pick_sketch_region: vi.fn(() => ({ sketch: () => 20n, region: () => 21n, free: vi.fn() })),
    sketch_edge_island: vi.fn(() => 5n),
    sketch_island_edges: vi.fn(() => new BigUint64Array(EDGES)),
    sketch_curve_edges: vi.fn(() => new BigUint64Array([])),
    sketch_edge_endpoints: vi.fn((_s: bigint, e: bigint) => {
      const k = EDGES.indexOf(e)
      return new Float64Array([...RIM[k], ...RIM[(k + 1) % RIM.length]])
    }),
    sketch_edge_curve: vi.fn(() => 44n),
    sketch_curve_geom: vi.fn(() => new Float64Array([0, 0, 0, 1])),
    sketch_plane: vi.fn((s: bigint) =>
      s === 9n ? new Float64Array([0, 0, 0, 0, 0, 1]) : new Float64Array([0, 0, 0, 0, 1, 0]),
    ),
    region_boundary: vi.fn(() => new Float32Array([1, 0, 0, 1, 0, 0.2, 1.2, 0, 0.2])),
    node_parent: vi.fn(() => undefined),
    follow_me_along_edges: vi.fn(follow),
  } as unknown as WasmScene
}

function setup(commitError?: string) {
  const preview = new THREE.Group()
  const tool = new FollowMeTool(circleScene(commitError), preview, vi.fn(), vi.fn(), vi.fn(), [])
  const colors = () => preview.children.map((c) => ((c as THREE.Mesh).material as THREE.MeshBasicMaterial).color.getHex())
  return { tool, colors }
}

describe('FollowMeTool: the start verdict after an abandoned or refused gesture', () => {
  it('returns when Escape ends the drag and the same profile is hovered', () => {
    const { tool, colors } = setup()
    tool.onPointerDown(null, RAY) // path
    tool.onPointerMove(null, RAY) // hover the profile
    expect(colors().filter((c) => c === cueColors().ok)).toHaveLength(2)
    tool.onPointerDown(null, RAY) // arm
    tool.onKey(key('Escape'))
    tool.onPointerMove(null, RAY)
    expect(colors().filter((c) => c === cueColors().ok)).toHaveLength(2)
  })

  it('returns when the release is refused and the same profile is hovered', () => {
    const { tool, colors } = setup('SweepSelfIntersects: no')
    tool.onPointerDown(null, RAY)
    tool.onPointerMove(null, RAY)
    tool.onPointerDown(null, RAY)
    tool.onPointerUp(null, RAY) // refused
    tool.onPointerMove(null, RAY)
    expect(colors().filter((c) => c === cueColors().ok)).toHaveLength(2)
  })
})
