/**
 * Audit reproductions for EditVertexTool: each test states what a person
 * should see and fails while the defect is present.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { EditVertexTool } from './EditVertexTool'
import { toolHasArmedGesture, type Snap, type Tool } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { ctxOfPlane } from './planeUnits'
import { draftMock } from './draftMock'
import { planeUnitsMock } from './planeUnitsMock'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const snap = (x: number, y: number, z = 0): Snap => ({ x, y, z, kind: 'endpoint' })

function setup(over: Record<string, unknown> = {}) {
  const ctx = ctxOfPlane([0, 0, 0], [0, 0, 1]) as string
  const dm = draftMock({ failEnd: () => null })
  const scene = {
    history_generation: vi.fn(() => 1n),
    pick_sketch_vertex: vi.fn(() => ({ sketch: () => 7n, vertex: () => 9n, x: () => 1, y: () => 1, z: () => 0, free: vi.fn() })),
    pick_face: vi.fn(() => undefined),
    face_plane: vi.fn(() => new Float64Array([0, 0, 1, 0, 0, 1])),
    face_normal: vi.fn(() => new Float64Array([0, 0, 1])),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    ...planeUnitsMock({ [ctx]: { units: [{ key: 1, edges: [{ key: 2, a: [1, 1, 0], b: [0, 1, 0] }] }] } }),
    ...dm.members,
    ...over,
  }
  const preview = new THREE.Group()
  const onToast = vi.fn()
  const tool = new EditVertexTool(scene as unknown as WasmScene, preview, vi.fn(), onToast, vi.fn())
  return { scene, tool, preview, onToast }
}

/** A picked vertex, then `hook` as the host calls it (only when defined). */
function pickThen(hook: 'onHistoryChanged' | 'onDocumentReset') {
  const t = setup()
  t.tool.onPointerDown(snap(1, 1), RAY)
  expect(t.preview.children.length).toBeGreaterThan(0)
  ;(t.tool as unknown as Record<string, (() => void) | undefined>)[hook]?.()
  return t
}

describe('EditVertexTool audit', () => {
  // F3
  it('undo ends a picked-up point, so the next click does not move anything', () => {
    const t = pickThen('onHistoryChanged')
    expect(t.preview.children).toHaveLength(0)
    t.scene.pick_sketch_vertex.mockReturnValue(undefined as never)
    t.tool.onPointerDown(snap(2, 2), RAY)
    expect(t.scene.draft_move_vertex).not.toHaveBeenCalled()
  })

  // F3
  it('loading a document ends a picked-up point', () => {
    const t = pickThen('onDocumentReset')
    expect(t.preview.children).toHaveLength(0)
    t.scene.pick_sketch_vertex.mockReturnValue(undefined as never)
    t.tool.onPointerDown(snap(2, 2), RAY)
    expect(t.scene.draft_move_vertex).not.toHaveBeenCalled()
  })

  // F7
  it('a picked-up point counts as armed, so Escape cancels it before leaving the context', () => {
    const t = setup()
    t.tool.onPointerDown(snap(1, 1), RAY)
    expect(toolHasArmedGesture(t.tool)).toBe(true)
  })

  // F21
  it('a click on drawing seen through a component instance picks it up', () => {
    const face = ctxOfPlane([0, 0, 1], [0, 0, 1], 42n) as string
    const t = setup({
      pick_sketch_vertex: vi.fn(() => undefined),
      pick_face: vi.fn(() => ({ object: () => 3n, face: () => 4n, depth: () => 5, instance: () => 42n, free: () => {} })),
      instance_pose: vi.fn(() => new Float64Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0])),
      ...planeUnitsMock({ [face]: { units: [{ key: 1, edges: [{ key: 2, a: [1, 1, 1], b: [0, 1, 1] }] }] } }),
    })
    t.tool.onPointerDown(snap(1, 1), { origin: [1, 1, 5], direction: [0, 0, -1] })
    expect(t.preview.children.length).toBeGreaterThan(0)
  })

  // A drawing frozen by a lock is listed as context drawing, like one outside
  // the open group; a locked solid's own entry is not.
  it.each([
    ['a locked group, listed as context', true],
    ['a locked solid', false],
  ])('a point of %s shows the lock on hover and at the click', (_name, context) => {
    const ctx = ctxOfPlane([0, 0, 0], [0, 0, 1]) as string
    const edges = [{ key: 2, a: [1, 1, 0] as [number, number, number], b: [0, 1, 0] as [number, number, number], sketch: '7' }]
    const t = setup({
      ...planeUnitsMock({ [ctx]: { units: [{ key: 1, edges }] } }),
      plane_units_all_json: vi.fn(() => JSON.stringify([
        { plane: [0, 0, 0, 0, 0, 1], sketch: 7, context, units: [] },
      ])),
      sketch_owner_object: vi.fn(() => 3n),
      node_locked: vi.fn(() => true),
      node_frozen: vi.fn(() => ({ kind: 'object', id: 3n })),
    })
    t.tool.onPointerMove(snap(1, 1), RAY)
    expect(t.tool.hoverHint()).toBe('Locked')
    t.tool.onPointerDown(snap(1, 1), RAY)
    expect(t.onToast).toHaveBeenCalledWith('Locked', 'LockedHint:object:3')
    expect(t.tool.hasArmedGesture()).toBe(false)
  })
})
