/**
 * MoveTool on a point of the drawing: with nothing selected, a click on an
 * endpoint of the drawing picks up just that point (its lines follow), as
 * SketchUp's Move does on a hovered endpoint — one draft
 * (`draft_stretch_vertex`) on the point's plane context. A selection, the copy
 * toggle, or a click off a point keeps Move's object behavior.
 */

import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { MoveTool } from './MoveTool'
import type { Snap } from './types'
import type { Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import type { NodeRef } from '../panels/treeModel'
import { ctxOfPlane } from './planeUnits'
import { draftMock, type DraftLog } from './draftMock'
import { planeUnitsMock, type MockListing } from './planeUnitsMock'

vi.mock('../platform', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../platform')>()
  return { ...actual, isMac: true, COPY_MODIFIER_KEY: 'Alt', COPY_MODIFIER_LABEL: 'Option' }
})

const CTX_GROUND = ctxOfPlane([0, 0, 0], [0, 0, 1]) as string
const down = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const endpoint = (x: number, y: number, z = 0): Snap => ({ x, y, z, kind: 'endpoint' })
const ground = (x: number, y: number, z = 0): Snap => ({ x, y, z, kind: 'ground' })
const key = (k: string): KeyboardEvent =>
  ({ key: k, repeat: false, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

// A 1 m square on the ground, as one unit of four lines.
const square: [number, number, number][] = [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]]
const listing: MockListing = {
  units: [{ key: 1, edges: square.map((a, i) => ({ key: 21 + i, a, b: square[(i + 1) % 4] })) }],
}

function makeScene(opts: { pickAt?: [number, number, number] | null; endThrows?: string } = {}) {
  const dm = draftMock({ failEnd: () => (opts.endThrows !== undefined ? new Error(opts.endThrows) : null) })
  const pickAt = opts.pickAt === undefined ? [1, 1, 0] : opts.pickAt
  const scene = {
    draftLog: dm.log,
    axes: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])),
    history_generation: vi.fn(() => 1n),
    pick_sketch_vertex: vi.fn(() => (pickAt === null
      ? undefined
      : { sketch: () => 7n, vertex: () => 9n, x: () => pickAt[0], y: () => pickAt[1], z: () => pickAt[2], free: vi.fn() })),
    pick_face: vi.fn(() => undefined),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    transform_selection: vi.fn(),
    annotation_ids: vi.fn(() => new BigUint64Array()),
    history_bracket_open: vi.fn(),
    history_bracket_commit: vi.fn(),
    history_bracket_abort: vi.fn(),
    draft_remove_edges: vi.fn(),
    ...planeUnitsMock({ [CTX_GROUND]: listing }),
    ...dm.members,
  }
  return scene as unknown as WasmScene & { draftLog: DraftLog } & typeof scene
}

function makeTool(scene: WasmScene, acquired: NodeRef[] | null = null) {
  const preview = new THREE.Group()
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const onVertex = vi.fn()
  const acquire = vi.fn(() => acquired)
  const tool = new MoveTool(scene, preview, null, [], onCommit, onToast)
  tool.setSelectionAcquirer(acquire, () => { /* no-op */ })
  tool.setVertexHooks(onVertex)
  return { tool, preview, onCommit, onToast, onVertex, acquire }
}

describe('MoveTool — a point of the drawing', () => {
  it('hovering an endpoint offers the point: no shape highlight, a point hint', () => {
    const scene = makeScene()
    const { tool } = makeTool(scene)
    tool.onPointerMove(endpoint(1, 1), down(1, 1))
    expect(tool.clickAcquire()).toBeNull()
    expect(tool.statusHint()).toMatch(/point/i)
    // Off the point the shape is what a click takes again.
    tool.onPointerMove(ground(0.5, 0.5), down(0.5, 0.5))
    expect(tool.clickAcquire()).not.toBeNull()
  })

  it('a dragged point has no copy, and its hint offers none', () => {
    const { tool } = makeTool(makeScene())
    tool.onPointerDown(endpoint(1, 1), down(1, 1))
    expect(tool.statusHint()).toContain('arrow keys lock an axis')
    expect(tool.statusHint()).not.toContain('copy')
  })

  it('over a guide on a drawn corner the click takes the guide, and the hover says no more', () => {
    const { tool } = makeTool(makeScene())
    tool.setGuideHooks(() => 3n, vi.fn(), () => 3n)
    tool.onPointerMove(endpoint(1, 1), down(1, 1))
    expect(tool.statusHint()).toBe('Click the object you want to move.')
    expect(tool.clickAcquire()).toEqual({ guides: true, nodes: true })
  })

  it('click, click moves just that point in one draft on its plane', () => {
    const scene = makeScene()
    const { tool, preview, onVertex, acquire, onToast } = makeTool(scene)
    tool.onPointerDown(endpoint(1, 1), down(1, 1))
    expect(acquire).not.toHaveBeenCalled()
    expect(preview.children.length).toBeGreaterThan(0) // the incident-edge ghost
    expect(tool.snapConstraint()?.constraintPlane).toEqual({ point: [0, 0, 0], normal: [0, 0, 1] })
    tool.onPointerMove(endpoint(1.5, 1.25), down(1.5, 1.25))
    tool.onPointerDown(endpoint(1.5, 1.25), down(1.5, 1.25))

    expect(scene.draftLog.begins).toHaveLength(1)
    expect(scene.draftLog.begins[0].kind).toBe('ctx')
    expect(scene.draftLog.begins[0].args[0]).toBe(CTX_GROUND)
    expect(scene.draftLog.moves).toEqual([[[1, 1, 0], [1.5, 1.25, 0]]])
    expect(onVertex).toHaveBeenCalledTimes(1)
    expect(onToast).not.toHaveBeenCalled()
    expect(scene.transform_selection).not.toHaveBeenCalled()
  })

  it('a typed distance moves the point that far along the drag', () => {
    const scene = makeScene()
    const { tool, onVertex } = makeTool(scene)
    tool.onPointerDown(endpoint(1, 1), down(1, 1))
    tool.onPointerMove(ground(3, 1), down(3, 1))
    for (const ch of '0.5') tool.onKey(key(ch))
    tool.onKey(key('Enter'))
    expect(scene.draftLog.moves).toHaveLength(1)
    const [, to] = scene.draftLog.moves[0]
    expect(to[0]).toBeCloseTo(1.5)
    expect(to[1]).toBeCloseTo(1)
    expect(to[2]).toBeCloseTo(0)
    expect(onVertex).toHaveBeenCalledTimes(1)
  })

  it('a locked blue axis lifts a free corner off its plane: its lines are drawn again there', () => {
    const scene = makeScene()
    const { tool, onVertex, onToast } = makeTool(scene)
    tool.onPointerDown(endpoint(1, 1), down(1, 1))
    tool.onKey(key('ArrowUp'))
    expect(tool.snapConstraint()?.constraintPlane).toBeUndefined()
    tool.onPointerDown({ x: 1, y: 1, z: 0.3, kind: 'on-axis' }, down(1, 1))
    expect(onToast).not.toHaveBeenCalled()
    expect(onVertex).toHaveBeenCalledTimes(1)
    expect(scene.draft_remove_edges).toHaveBeenCalledTimes(1)
    expect(scene.draftLog.segments).toEqual([
      [1, 0, 0, 1, 1, 0.3],
      [0, 1, 0, 1, 1, 0.3],
    ])
  })

  it('a refused move toasts and refreshes nothing', () => {
    const scene = makeScene({ endThrows: 'DegenerateSegment: an edge would collapse' })
    const { tool, onVertex, onToast } = makeTool(scene)
    tool.onPointerDown(endpoint(1, 1), down(1, 1))
    tool.onPointerDown(endpoint(0, 1), down(0, 1))
    expect(onToast).toHaveBeenCalledTimes(1)
    expect(onVertex).not.toHaveBeenCalled()
    expect(scene.draftLog.cancelled).toBe(1)
  })

  it('Escape drops the point and clears the ghost', () => {
    const scene = makeScene()
    const { tool, preview } = makeTool(scene)
    tool.onPointerDown(endpoint(1, 1), down(1, 1))
    tool.onKey(key('Escape'))
    expect(preview.children).toHaveLength(0)
    expect(tool.gestureInFlight()).toBe(false)
    expect(scene.draftLog.begins).toHaveLength(0)
  })

  it('a click off a point takes the shape as before', () => {
    const scene = makeScene({ pickAt: null })
    const shape: NodeRef = { kind: 'object', id: 3n } as NodeRef
    const { tool, acquire } = makeTool(scene, [shape])
    tool.onPointerDown(ground(0.5, 0.5), down(0.5, 0.5))
    expect(acquire).toHaveBeenCalledTimes(1)
  })

  it('with a selection, an endpoint click is the base point of the selection move', () => {
    const scene = makeScene()
    const { tool, acquire } = makeTool(scene)
    tool.setSelection([{ kind: 'object', id: 3n } as NodeRef])
    tool.onPointerMove(endpoint(1, 1), down(1, 1))
    expect(tool.statusHint()).not.toMatch(/pick up this point/i)
    tool.onPointerDown(endpoint(1, 1), down(1, 1))
    expect(acquire).not.toHaveBeenCalled()
    expect(scene.pick_sketch_vertex).not.toHaveBeenCalled()
  })

  it('the copy toggle keeps taking whole shapes', () => {
    const scene = makeScene()
    const { tool, acquire } = makeTool(scene, [{ kind: 'object', id: 3n } as NodeRef])
    tool.onKey(key('Alt'))
    tool.onPointerDown(endpoint(1, 1), down(1, 1))
    expect(acquire).toHaveBeenCalledTimes(1)
    expect(scene.draftLog.begins).toHaveLength(0)
  })

  it('without the vertex hooks Move never picks points', () => {
    const scene = makeScene()
    const tool = new MoveTool(scene, new THREE.Group(), null, [], vi.fn(), vi.fn())
    tool.onPointerMove(endpoint(1, 1), down(1, 1))
    expect(scene.pick_sketch_vertex).not.toHaveBeenCalled()
  })
})
