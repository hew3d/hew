/**
 * ProjectTool: a typed entry keeps every character it is given, and text that
 * cannot be read commits nothing.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { ProjectTool, nearestOnLine } from './ProjectTool'
import { projectSourceOf } from './projectSource'
import type { NodeRef } from '../panels/treeModel'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { PlaneUnitsScene } from './planeUnits'
import { describeEndedWindow, shiftableHistory } from '../test/endedWindowSuite'

const RAY: Ray = { origin: [3, 3, 5], direction: [0, 0, -1] }
/** Sideways at the region's height: its closest point on the depth line is t = 0.2. */
const SIDE: Ray = { origin: [3, 0.5, 0.8], direction: [-1, 0, 0] }
const SKETCH: NodeRef = { kind: 'sketch', id: 3n }
const RING = new Float32Array([0, 0, 1, 1, 0, 1, 1, 1, 1, 0, 1, 1])

function previewMesh() {
  return {
    positions: () => new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]),
    normals: () => new Float32Array([0, 0, 1, 0, 0, 1, 0, 0, 1]),
    indices: () => new Uint32Array([0, 1, 2]),
    edge_positions: () => new Float32Array(),
    free: vi.fn(),
  }
}

function makeScene(opts: { hit?: boolean; instance?: bigint; imprintThrows?: string; depthThrows?: string; previewThrows?: string } = {}) {
  let generation = 0n
  const depthCalls: unknown[][] = []
  const previewCalls: unknown[][] = []
  const scene = {
    pick_face: () =>
      opts.hit === false
        ? undefined
        : { object: () => 7n, face: () => 2n, instance: () => opts.instance, free: vi.fn() },
    node_parent: () => undefined,
    // The sketch sits above the unit cube, facing +z; the projection runs down.
    sketch_plane: () => new Float64Array([0, 0, 3, 0, 0, 1]),
    object_mesh: () => ({ positions: () => new Float32Array([0, 0, 0, 1, 1, 1]), free: vi.fn() }),
    face_boundary: () => RING,
    history_generation: () => generation,
    undo_depth: () => 1,
    scene_undo: vi.fn(() => {
      generation += 1n
      return { free: vi.fn() }
    }),
    scene_redo: vi.fn(() => ({ free: vi.fn() })),
    project_imprint_preview: vi.fn(() => {
      if (opts.imprintThrows !== undefined) throw new Error(opts.imprintThrows)
      return new Float32Array([0, 0, 1, 1, 0, 1])
    }),
    project_imprint: vi.fn(() => {
      if (opts.imprintThrows !== undefined) throw new Error(opts.imprintThrows)
      generation += 1n
      return new BigUint64Array([2n, 3n])
    }),
    project_depth_preview: vi.fn((...args: unknown[]) => {
      previewCalls.push(args)
      if (opts.previewThrows !== undefined) throw new Error(opts.previewThrows)
      return previewMesh()
    }),
    project_depth: vi.fn((...args: unknown[]) => {
      depthCalls.push(args)
      if (opts.depthThrows !== undefined) throw new Error(opts.depthThrows)
      generation += 1n
      return {
        objects_touched: () => new BigUint64Array([7n]),
        components_touched: () => new BigUint64Array(),
        instances_touched: () => new BigUint64Array(),
        free: vi.fn(),
      }
    }),
  }
  return { scene, depthCalls, previewCalls }
}

function makeTool(selection: NodeRef[] = [SKETCH], opts: Parameters<typeof makeScene>[0] = {}) {
  const { scene, depthCalls, previewCalls } = makeScene(opts)
  const preview = new THREE.Group()
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const tool = new ProjectTool(scene as unknown as WasmScene, preview, selection, onCommit, onToast)
  tool.setFaceEligibility(() => true)
  return { tool, scene, preview, depthCalls, previewCalls, onCommit, onToast }
}

const key = (k: string) => ({ key: k, repeat: false }) as KeyboardEvent
const type = (tool: ProjectTool, text: string) => {
  for (const k of text) tool.onKey(key(k))
}

const UNREADABLE = ['1,000.5', '1.2.3']

function setupDepth() {
  const { scene, depthCalls } = makeScene()
  const onMeasurement = vi.fn()
  const tool = new ProjectTool(scene as unknown as WasmScene, new THREE.Group(), [SKETCH], vi.fn(), vi.fn(), onMeasurement)
  tool.setFaceEligibility(() => true)
  tool.onPointerDown(null, RAY) // draws the imprint, starts the depth stage
  const box = () => onMeasurement.mock.calls.at(-1)![0] as string
  return { tool, scene, depthCalls, box }
}

describe.each(UNREADABLE)('ProjectTool, typed %s', (text) => {
  it('depth stage: keeps every character; Enter commits nothing and keeps the entry', () => {
    const t = setupDepth()
    type(t.tool, text)
    expect(t.box()).toContain(text)
    t.tool.onKey(key('Enter'))
    t.tool.onKey(key('Enter'))
    expect(t.depthCalls).toHaveLength(0)
    t.tool.onKey(key('Backspace'))
    expect(t.box()).toContain(text.slice(0, -1))
  })

  it('retype window: keeps every character; Enter redoes nothing and keeps the entry', () => {
    const t = setupDepth()
    type(t.tool, '2mm')
    t.tool.onKey(key('Enter'))
    expect(t.depthCalls).toHaveLength(1)
    type(t.tool, text)
    expect(t.box()).toContain(text)
    t.tool.onKey(key('Enter'))
    expect(t.scene.scene_undo).not.toHaveBeenCalled()
    expect(t.depthCalls).toHaveLength(1)
    t.tool.onKey(key('Backspace'))
    expect(t.box()).toContain(text.slice(0, -1))
  })
})

describe('ProjectTool, a click with an unreadable depth typed', () => {
  it('commits nothing and shows the entry red', () => {
    const { scene, depthCalls } = makeScene()
    const onMeasurement = vi.fn()
    const tool = new ProjectTool(scene as unknown as WasmScene, new THREE.Group(), [SKETCH], vi.fn(), vi.fn(), onMeasurement)
    tool.setFaceEligibility(() => true)
    tool.onPointerDown(null, RAY)
    type(tool, '1,000.5')
    tool.onPointerDown(null, SIDE)
    expect(depthCalls).toHaveLength(0)
    expect(onMeasurement.mock.calls.at(-1)?.[1]?.blocked?.code).toBe('TypedValueUnused')
  })

  it('never previews a prefix of the entry', () => {
    const { scene, previewCalls } = makeScene()
    const tool = new ProjectTool(scene as unknown as WasmScene, new THREE.Group(), [SKETCH], vi.fn(), vi.fn(), vi.fn())
    tool.setFaceEligibility(() => true)
    tool.onPointerDown(null, RAY)
    tool.onPointerMove(null, SIDE)
    const pointer = previewCalls.at(-1)?.[3]
    type(tool, '1.2')
    expect(previewCalls.at(-1)?.[3]).toBe(1.2)
    type(tool, '.')
    expect(previewCalls.at(-1)?.[3]).toBe(pointer)
  })
})
