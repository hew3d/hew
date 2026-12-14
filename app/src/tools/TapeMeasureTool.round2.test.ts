/**
 * Review round 2, D15 and D17 for Tape Measure.
 * D15: a second host disarm with text in the ended buffer clears the buffer.
 * D17: a pointer press with no snap closes an open guide-recall window.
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

describe('TapeMeasureTool review round 2', () => {
  it('D15: the second forgetRecall with text in the ended buffer clears the buffer', () => {
    const s = setup()
    s.tool.forgetRecall() // the guide window ends
    s.tool.onKey(key('5'))
    expect(s.last()).toContain('5')
    s.tool.forgetRecall()
    expect(s.last()).toBe('')
    expect(s.onMeasurement.mock.calls.at(-1)?.[1]?.blocked).toBeUndefined()
    expect(s.tool.hasArmedGesture()).toBe(false)
    s.tool.onKey(key('3'))
    expect(s.last()).not.toContain('53')
  })

  it('D17: a press with a null snap closes the open guide-recall window', () => {
    const s = setup()
    s.tool.onPointerDown(null, RAY)
    for (const ch of '7') s.tool.onKey(key(ch))
    s.tool.onKey(key('Enter'))
    // The window closed: the digits do not retype (undo + re-add) the old guide.
    expect(s.scene.scene_undo).not.toHaveBeenCalled()
  })
})
