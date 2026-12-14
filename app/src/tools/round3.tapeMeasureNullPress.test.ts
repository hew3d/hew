/**
 * Fix round 3, FC-1: a press with no snap clears the idle typed buffer and
 * its readout along with the guide-recall window, like a press with a snap.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { TapeMeasureTool } from './TapeMeasureTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const snap = (o: Partial<Snap> = {}): Snap => ({ x: 0, y: 0, z: 0, kind: 'ground', ...o })
const key = (k: string) => ({ key: k, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

function setup() {
  let gen = 7n
  const scene = {
    edge_endpoints: vi.fn(() => new Float64Array([0, 0, 0, 2, 0, 0])),
    history_generation: vi.fn(() => gen),
    undo_depth: vi.fn(() => 0),
    scene_undo: vi.fn(() => { gen += 1n; return { free() { /* no-op */ } } }),
    scene_redo: vi.fn(() => { gen += 1n; return { free() { /* no-op */ } } }),
    add_guide_line: vi.fn(() => { gen += 1n }),
    add_guide_point: vi.fn(),
    pick_sketch: vi.fn(() => undefined),
    sketch_plane: vi.fn(() => undefined),
    pick_face: vi.fn(() => undefined),
    axes: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])),
  }
  const onMeasurement = vi.fn()
  const tool = new TapeMeasureTool(
    scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), onMeasurement, vi.fn(), vi.fn(), false,
  )
  tool.onPointerDown(snap({ x: 1, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }), RAY)
  tool.onPointerMove(snap({ x: 1, y: 0.5 }), RAY)
  tool.onPointerDown(snap({ x: 1, y: 0.5 }), RAY)
  const last = (): string => String(onMeasurement.mock.calls.at(-1)?.[0] ?? '')
  return { tool, scene, onMeasurement, last }
}

describe('TapeMeasureTool fix round 3', () => {
  it('FC-1: a null-snap press clears the idle typed buffer and its readout', () => {
    const s = setup()
    s.tool.onKey(key('5'))
    expect(s.last()).toContain('5')
    s.tool.onPointerDown(null, RAY)
    expect(s.last()).toBe('')
    expect(s.tool.hasArmedGesture()).toBe(false)
    s.tool.onKey(key('3'))
    expect(s.last()).not.toContain('53')
  })
})
