/**
 * PathArrayTool: a typed entry keeps every character it is given, and text that
 * cannot be read commits nothing.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { PathArrayTool } from './PathArrayTool'
import type { NodeRef } from '../panels/treeModel'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { describeEndedWindow, shiftableHistory } from '../test/endedWindowSuite'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const BOX: NodeRef = { kind: 'object', id: 7n }

function makeScene(opts: { arrayThrows?: string; boxLengthX?: number; spacingX?: number; lineReachX?: number } = {}) {
  let generation = 0n
  const calls: unknown[][] = []
  const scene = {
    pick_sketch_edge: () => ({ sketch: () => 3n, edge: () => 11n, free: vi.fn() }),
    pick_face: () => undefined,
    sketch_edge_island: () => 1n,
    sketch_island_edges: () => new BigUint64Array([11n, 12n]),
    sketch_edge_endpoints: () => new Float64Array([0, 0, 0, 1, 0, 0]),
    face_boundary: () => new Float64Array(),
    max_array_count: () => 1000,
    history_generation: () => generation,
    undo_depth: () => 1,
    scene_undo: vi.fn(() => {
      generation += 1n
      return { free: vi.fn() }
    }),
    scene_redo: vi.fn(() => ({ free: vi.fn() })),
    array_along_path_preview_transforms: vi.fn((_p: string, count: number) => {
      const out = new Float64Array(12 * (count - 1))
      // With a spacing given: identity placements marching along +x.
      if (opts.spacingX !== undefined) {
        for (let i = 0; i < count - 1; i += 1) {
          out.set([1, 0, 0, opts.spacingX * (i + 1), 0, 1, 0, 0, 0, 0, 1, 0], i * 12)
        }
      }
      return out
    }),
    // A component instance (id 9) of that same box, with a drawn line reaching
    // `lineReachX` along +x: its extent counts the line, the part does not.
    instance_pose: () => new Float64Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]),
    instance_expanded_members: () => new BigUint64Array([7n]),
    instance_expanded_local_poses: () => new Float64Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]),
    instance_sketch_bounds: () => new Float64Array([0, 0, 0, opts.lineReachX ?? 0, 0.1, 0.1]),
    ...(opts.boxLengthX !== undefined
      ? { object_bounds: () => new Float64Array([0, 0, 0, opts.boxLengthX ?? 0, 0.1, 0.1]) }
      : {}),
    array_along_path: vi.fn((...args: unknown[]) => {
      calls.push(args)
      if (opts.arrayThrows !== undefined) throw new Error(opts.arrayThrows)
      generation += 1n
      return [{ kind: 'object', id: 20n }]
    }),
  }
  return { scene, calls }
}

function makeTool(selection: NodeRef[] = [BOX], opts: { arrayThrows?: string; boxLengthX?: number; spacingX?: number; lineReachX?: number } = {}) {
  const { scene, calls } = makeScene(opts)
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const tool = new PathArrayTool(
    scene as unknown as WasmScene,
    new THREE.Group(),
    null,
    selection,
    onCommit,
    onToast,
  )
  tool.setFaceEligibility(() => true)
  return { tool, scene, calls, onCommit, onToast }
}

const key = (k: string) => ({ key: k, repeat: false }) as KeyboardEvent
const type = (tool: PathArrayTool, text: string) => {
  for (const k of text) tool.onKey(key(k))
}
const enter = (tool: PathArrayTool) => tool.onKey(key('Enter'))
const alt = (tool: PathArrayTool) => tool.onKey(key('Alt'))

const UNREADABLE = ['1,000.5', '1.2.3']

function setupPath() {
  const { scene, calls } = makeScene()
  const onMeasurement = vi.fn()
  const tool = new PathArrayTool(scene as unknown as WasmScene, new THREE.Group(), null, [BOX], vi.fn(), vi.fn(), onMeasurement)
  tool.setFaceEligibility(() => true)
  tool.onPointerDown(null, RAY) // path
  const box = () => onMeasurement.mock.calls.at(-1)![0] as string
  return { tool, scene, calls, box }
}

describe.each(UNREADABLE)('PathArrayTool, typed %s', (text) => {
  it('keeps every character; Enter copies nothing and keeps the entry', () => {
    const t = setupPath()
    type(t.tool, text)
    expect(t.box()).toBe(text)
    enter(t.tool)
    enter(t.tool)
    expect(t.calls).toHaveLength(0)
    t.tool.onKey(key('Backspace'))
    expect(t.box()).toBe(text.slice(0, -1))
  })

  it('retype window: Enter redoes nothing and keeps the entry', () => {
    const t = setupPath()
    type(t.tool, '6')
    enter(t.tool)
    expect(t.calls).toHaveLength(1)
    type(t.tool, text)
    expect(t.box()).toBe(text)
    enter(t.tool)
    expect(t.scene.scene_undo).not.toHaveBeenCalled()
    expect(t.calls).toHaveLength(1)
    t.tool.onKey(key('Backspace'))
    expect(t.box()).toBe(text.slice(0, -1))
  })
})
