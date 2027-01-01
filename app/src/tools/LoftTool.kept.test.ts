/**
 * LoftTool: a typed entry keeps every character it is given, and text that
 * cannot be read commits nothing.
 */
import { afterEach, beforeEach, describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { LoftTool } from './LoftTool'
import { loftUseUpSetting } from '../preview/loftOutlines'
import { requiresPreview } from '../test/requiresPreview'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { Snap } from './types'

const meshStub = () => ({
  positions: () => new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]),
  normals: () => new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]),
  indices: () => new Uint32Array([0, 1, 2]),
  edge_positions: () => new Float32Array([0, 0, 0, 1, 0, 0]),
  free: vi.fn(),
})

const SQUARE = [0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0]
const rayAt = (x: number): Ray => ({ origin: [x, 0, 5], direction: [0, 0, -1] })
function key(k: string): KeyboardEvent {
  return { key: k, ctrlKey: false, metaKey: false } as KeyboardEvent
}

/** Regions are chosen by the ray's x: 1 -> region 11, 2 -> region 12. */
function setup(over: Record<string, unknown> = {}) {
  const scene = {
    pick_sketch_region: vi.fn((ox: number) =>
      ox === 1 || ox === 2 ? { sketch: () => 7n, region: () => BigInt(10 + ox), free: vi.fn() } : undefined),
    pick_sketch_region_in_instance: vi.fn(),
    pick_face: vi.fn(() => undefined),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    region_boundary: vi.fn(() => new Float32Array(SQUARE)),
    pick_sketch_edge: vi.fn(() => undefined),
    sketch_edge_island: vi.fn(),
    sketch_island_edges: vi.fn(),
    sketch_edge_endpoints: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0])),
    loft_preview: vi.fn((_j: string) => meshStub()),
    loft: vi.fn((_j: string) => 60n),
    loft_start_points: vi.fn((_j: string) => new Float64Array([4, 0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0, 4, 0, 0, 1, 1, 0, 1, 1, 1, 1, 1, 0, 1])),
    ...over,
  }
  const preview = new THREE.Group()
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const tool = new LoftTool(scene as unknown as WasmScene, preview, onCommit, onToast)
  return { scene, tool, preview, onCommit, onToast }
}
const lastSpec = (fn: ReturnType<typeof vi.fn>) => JSON.parse(fn.mock.calls.at(-1)![0] as string)

const UNREADABLE = ['1,000.5', '1.2.3']

describe.each(UNREADABLE)('LoftTool, typed %s', (text) => {
  it('keeps every character and Enter neither lofts nor clears', () => {
    const { scene } = setup()
    const onMeasurement = vi.fn()
    const tool = new LoftTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), onMeasurement)
    tool.onPointerDown(null, rayAt(1))
    tool.onPointerDown(null, rayAt(2))
    for (const k of text) tool.onKey(key(k))
    expect(onMeasurement.mock.calls.at(-1)![0]).toBe(text)
    tool.onKey(key('Enter'))
    expect(scene.loft).not.toHaveBeenCalled()
    tool.onKey(key('Backspace'))
    expect(onMeasurement.mock.calls.at(-1)![0]).toBe(text.slice(0, -1))
  })
})

describe('LoftTool, typed text it reads but cannot use', () => {
  it.each(['8', '30°', '50%'])('%s + Enter turns red and does not loft', (text) => {
    const { scene } = setup()
    const onMeasurement = vi.fn()
    const tool = new LoftTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), onMeasurement)
    tool.onPointerDown(null, rayAt(1))
    tool.onPointerDown(null, rayAt(2))
    for (const k of text) tool.onKey(key(k))
    tool.onKey(key('Enter'))
    expect(onMeasurement.mock.calls.at(-1)?.[1]?.blocked).toBeDefined()
    expect(scene.loft).not.toHaveBeenCalled()
    tool.onKey(key('Backspace'))
    expect(onMeasurement.mock.calls.at(-1)?.[1]?.blocked).toBeUndefined()
  })
})
