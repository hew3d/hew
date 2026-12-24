/**
 * A twist typed and shown in the box, then committed by clicking the profile
 * without Enter, is dropped without a word.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { FollowMeTool } from './FollowMeTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { requiresPreview } from '../test/requiresPreview'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const key = (k: string) => ({ key: k, ctrlKey: false, metaKey: false }) as KeyboardEvent
const typeText = (tool: FollowMeTool, text: string) => { for (const c of text) tool.onKey(key(c)) }

describe('FollowMeTool: a typed option still in the box at the commit click', () => {
  it('applies the twist to the sweep', (ctx) => {
    requiresPreview(ctx, 'follow-me-twist')
    const scene = {
      pick_sketch_edge: vi.fn(() => ({ sketch: () => 9n, edge: () => 1n, free: vi.fn() })),
      pick_face: vi.fn(() => undefined),
      pick_sketch_region: vi.fn(() => ({ sketch: () => 20n, region: () => 21n, free: vi.fn() })),
      sketch_edge_island: vi.fn(() => 5n),
      sketch_island_edges: vi.fn(() => new BigUint64Array([1n])),
      sketch_curve_edges: vi.fn(() => new BigUint64Array([])),
      sketch_edge_endpoints: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0])),
      node_parent: vi.fn(() => undefined),
      follow_me_along_edges: vi.fn(() => 77n),
      follow_me_along_edges_with: vi.fn(() => 78n),
    }
    const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), [])
    tool.onPointerDown(null, RAY) // path
    typeText(tool, '30deg')
    tool.onPointerDown(null, RAY) // profile: commits
    expect(scene.follow_me_along_edges).not.toHaveBeenCalled()
    expect(scene.follow_me_along_edges_with).toHaveBeenCalledTimes(1)
  })
})
