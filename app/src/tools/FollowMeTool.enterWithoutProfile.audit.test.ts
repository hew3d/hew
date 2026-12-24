/**
 * Enter on a typed length at the profile stage commits only against a hovered
 * sketch region. Over a solid face, or over nothing, it does nothing and says
 * nothing.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { FollowMeTool } from './FollowMeTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const key = (k: string) => ({ key: k, ctrlKey: false, metaKey: false }) as KeyboardEvent
const typeText = (tool: FollowMeTool, text: string) => { for (const c of text) tool.onKey(key(c)) }

function scene(overFace: boolean) {
  return {
    pick_sketch_edge: vi.fn(() => ({ sketch: () => 9n, edge: () => 1n, free: vi.fn() })),
    pick_face: vi.fn(() =>
      overFace ? { object: () => 30n, face: () => 31n, depth: () => 1, instance: () => undefined, free: vi.fn() } : undefined,
    ),
    pick_sketch_region: vi.fn(() => undefined),
    sketch_edge_island: vi.fn(() => 5n),
    sketch_island_edges: vi.fn(() => new BigUint64Array([1n])),
    sketch_curve_edges: vi.fn(() => new BigUint64Array([])),
    sketch_edge_endpoints: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0])),
    face_boundary: vi.fn(() => new Float32Array([0, 0, 1, 1, 0, 1, 1, 1, 1])),
    node_parent: vi.fn(() => undefined),
    follow_me_along_edges: vi.fn(() => 77n),
    follow_me_face_along_edges: vi.fn(() => 77n),
  }
}

function enterLength(overFace: boolean) {
  const s = scene(overFace)
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new FollowMeTool(s as unknown as WasmScene, new THREE.Group(), onCommit, onToast, onMeasurement, [])
  tool.onPointerDown(null, RAY) // path
  tool.onPointerMove(null, RAY) // hover: a solid face, or nothing
  typeText(tool, '5')
  onMeasurement.mockClear()
  tool.onKey(key('Enter'))
  const blocked = onMeasurement.mock.calls.filter((c) => c[1]?.blocked !== undefined).length
  return { answers: onCommit.mock.calls.length + onToast.mock.calls.length + blocked }
}

describe('FollowMeTool: Enter on a typed length with no sketch region hovered', () => {
  it('sweeps the hovered solid face or says why not', () => {
    expect(enterLength(true).answers).toBeGreaterThan(0)
  })

  it('says why not when nothing is hovered', () => {
    expect(enterLength(false).answers).toBeGreaterThan(0)
  })
})
