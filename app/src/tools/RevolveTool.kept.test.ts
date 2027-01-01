/**
 * RevolveTool: a typed entry keeps every character it is given, and text that
 * cannot be read commits nothing.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { RevolveTool } from './RevolveTool'
import { segmentsPerTurn } from './arcMath'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { NodeRef } from '../panels/treeModel'
import { draftRef } from './planeUnits'
import { describeEndedWindow, shiftableHistory } from '../test/endedWindowSuite'

// The profile: a 1 x 1 square in the XZ plane (y = 0), from x = 1 to 2.
const RING = [1, 0, 0, 2, 0, 0, 2, 0, 1, 1, 0, 1]
const RAY: Ray = { origin: [1.5, -5, 0.5], direction: [0, 1, 0] }

const meshStub = () => ({
  positions: () => new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]),
  normals: () => new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]),
  indices: () => new Uint32Array([0, 1, 2]),
  edge_positions: () => new Float32Array([0, 0, 0, 1, 0, 0]),
  free: vi.fn(),
})

function key(k: string): KeyboardEvent {
  return { key: k, ctrlKey: false, metaKey: false } as KeyboardEvent
}
function typeText(tool: RevolveTool, text: string): void {
  for (const c of text) tool.onKey(key(c))
}
const snapAt = (x: number, y: number, z: number, extra: Partial<Snap> = {}): Snap => ({
  x, y, z, kind: 'endpoint', ...extra,
})

// The same square as a drawn region of free sketch 3 (region handle 4), with
// its four edges in one island, as `plane_units_json` lists it.
const SQUARE: Array<[number[], number[]]> = [
  [[1, 0, 0], [2, 0, 0]], [[2, 0, 0], [2, 0, 1]], [[2, 0, 1], [1, 0, 1]], [[1, 0, 1], [1, 0, 0]],
]
const edgeKey = (i: number) => `00000000000000e${i}`
const planeListing = (extrude: { sketch: number; region: number } | null = { sketch: 3, region: 4 }) =>
  JSON.stringify({
    units: [{
      key: '00000000000000a0',
      edges: SQUARE.map(([a, b], i) => ({ key: edgeKey(i), a, b, store: { kind: 'free', sketch: 3 }, curve: null })),
      curves: [],
    }],
    regions: [{
      key: '00000000000000a1',
      outer: SQUARE.map(([a]) => a),
      holes: [],
      over: null,
      extrude,
    }],
  })

function setup(over: Record<string, unknown> = {}, selection: readonly NodeRef[] = []) {
  let gen = 1n
  const scene = {
    pick_sketch_region: vi.fn(() => ({ sketch: () => 3n, region: () => 4n, free: vi.fn() })),
    pick_sketch_region_in_instance: vi.fn(),
    pick_face: vi.fn(),
    plane_units_json: vi.fn(() => planeListing()),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 1, 0])),
    region_boundary: vi.fn(() => new Float32Array(RING)),
    sketch_edge_endpoints: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    edge_endpoints: vi.fn(),
    revolve_preview: vi.fn((_p: string, _s: string) => meshStub()),
    revolve: vi.fn((_p: string, _s: string) => { gen += 1n; return 50n }),
    revolve_in_instance: vi.fn(() => 51n),
    history_generation: vi.fn(() => gen),
    scene_undo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    scene_redo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    ...over,
  }
  const preview = new THREE.Group()
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new RevolveTool(scene as unknown as WasmScene, preview, onCommit, onToast, onMeasurement, selection)
  return { scene, tool, preview, onCommit, onToast, onMeasurement }
}

/** Pick the profile and the Z axis through the origin via a sketch edge. */
function toAngleStage(t: ReturnType<typeof setup>) {
  t.tool.onPointerMove(null, RAY)
  t.tool.onPointerDown(null, RAY) // profile
  const edgeSnap = snapAt(0, 0, 0.5, { kind: 'on-edge', elementKind: 'sketch-edge', sketch: 8n, element: 2n })
  t.tool.onPointerMove(edgeSnap, RAY)
  t.tool.onPointerDown(edgeSnap, RAY) // axis edge
}

const lastSpec = (scene: ReturnType<typeof setup>['scene']) =>
  JSON.parse((scene.revolve.mock.calls.at(-1) as unknown[])[1] as string)

const UNREADABLE = ['1,000.5', '1.2.3']

const box = (t: ReturnType<typeof setup>) => t.onMeasurement.mock.calls.at(-1)![0] as string

describe.each(UNREADABLE)('RevolveTool, typed %s', (text) => {
  it('angle stage: keeps every character and Enter commits nothing', () => {
    const t = setup()
    toAngleStage(t)
    typeText(t.tool, text)
    expect(box(t)).toContain(text)
    t.tool.onKey(key('Enter'))
    expect(t.scene.revolve).not.toHaveBeenCalled()
  })

  it('retype: keeps every character and Enter redoes nothing', () => {
    const t = setup()
    toAngleStage(t)
    typeText(t.tool, '90')
    t.tool.onKey(key('Enter'))
    expect(t.scene.revolve).toHaveBeenCalledTimes(1)
    typeText(t.tool, text)
    expect(box(t)).toContain(text)
    t.tool.onKey(key('Enter'))
    expect(t.scene.scene_undo).not.toHaveBeenCalled()
    expect(t.scene.revolve).toHaveBeenCalledTimes(1)
  })
})

describe('RevolveTool, typed text it reads but cannot use', () => {
  it.each(['angle', 'retype'])('%s stage: 50%% + Enter turns red and commits nothing', (stage) => {
    const t = setup()
    toAngleStage(t)
    if (stage === 'retype') {
      typeText(t.tool, '90')
      t.tool.onKey(key('Enter'))
    }
    const before = t.scene.revolve.mock.calls.length
    typeText(t.tool, '50%')
    t.tool.onKey(key('Enter'))
    expect(t.onMeasurement.mock.calls.at(-1)?.[1]?.blocked).toBeDefined()
    t.tool.showTypedEntry()
    expect(t.onMeasurement.mock.calls.at(-1)?.[1]?.blocked).toBeDefined()
    expect(t.scene.revolve).toHaveBeenCalledTimes(before)
    t.tool.onKey(key('Backspace'))
    expect(t.onMeasurement.mock.calls.at(-1)?.[1]?.blocked).toBeUndefined()
  })
})
