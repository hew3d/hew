/**
 * Undo or Redo during a live gesture ends it, also when the target survives
 * and has only moved: nothing commits afterwards from what was measured
 * before the history step.
 *
 * Every click lands on real geometry (`pick_face` answers for it), so a click
 * that would miss cannot pass for one that commits nothing.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { DimensionTool } from './DimensionTool'
import { MoveTool } from './MoveTool'
import { RotateTool } from './RotateTool'
import { initKernel, makeBox } from './endOnRed.kit'
import type { Ray } from '../viewport/math'
import type { Snap } from './types'

beforeAll(initKernel)

/** A stationary slab to click on, then the box the gesture acts on. */
function setup() {
  const scene = new Scene()
  const slab = makeBox(scene, -2, 2, 12, 5, 0.5)
  const box = makeBox(scene, 0, 0, 1, 1, 1)
  return { scene, slab, box }
}

/** What a click straight down at (x, y) hits. Fails the test on a miss. */
function pick(scene: Scene, x: number, y: number): { snap: Snap; ray: Ray } {
  const hit = scene.pick_face(x, y, 10, 0, 0, -1)
  if (hit === undefined) throw new Error(`the click at ${x}, ${y} misses`)
  const snap: Snap = {
    x, y, z: 10 - hit.depth(), kind: 'face', object: hit.object(), element: hit.face(), elementKind: 'face',
  }
  hit.free()
  return { snap, ray: { origin: [x, y, 10], direction: [0, 0, -1] } }
}

interface Clickable {
  onPointerMove(snap: Snap | null, ray: Ray): void
  onPointerDown(snap: Snap | null, ray: Ray): void
}

function click(scene: Scene, tool: Clickable, x: number, y: number): void {
  const { snap, ray } = pick(scene, x, y)
  tool.onPointerMove(snap, ray)
  tool.onPointerDown(snap, ray)
}

/** Undo or Redo as the Viewport does it: end the post-commit windows, step,
 *  tell the tool. */
function history(scene: Scene, step: 'undo' | 'redo', tool: object): void {
  const t = tool as { endRetype?(): void; onHistoryChanged?(): void }
  t.endRetype?.()
  ;(step === 'undo' ? scene.scene_undo() : scene.scene_redo()).free()
  t.onHistoryChanged?.()
}

/** [minX, maxX, minY, maxY] of an object. */
function extent(scene: Scene, id: bigint): number[] {
  const p = scene.object_mesh(id).positions()
  const xs: number[] = []
  const ys: number[] = []
  for (let i = 0; i < p.length; i += 3) {
    xs.push(p[i])
    ys.push(p[i + 1])
  }
  return [Math.min(...xs), Math.max(...xs), Math.min(...ys), Math.max(...ys)].map((v) => Math.round(v * 1e6) / 1e6 + 0)
}

const moveTool = (scene: Scene, box: bigint): MoveTool =>
  new MoveTool(scene as never, new THREE.Group(), null, [{ kind: 'object', id: box }], () => {}, () => {})

const rotateTool = (scene: Scene, box: bigint): RotateTool =>
  new RotateTool(scene as never, new THREE.Group(), null, [{ kind: 'object', id: box }], () => {}, () => {})

/** Move the box +5 in x, as one history step. */
function moveFive(scene: Scene, box: bigint): void {
  const move = moveTool(scene, box)
  click(scene, move, 0.5, 3)
  click(scene, move, 5.5, 3)
  expect(extent(scene, box)).toEqual([5, 6, 0, 1])
}

describe('Move: a history step during a move ends it', () => {
  it('Undo that moves the box: the next click leaves it where the undo put it', () => {
    const { scene, box } = setup()
    moveFive(scene, box)
    const tool = moveTool(scene, box)
    click(scene, tool, 5.5, 3)
    const hover = pick(scene, 6.5, 3)
    tool.onPointerMove(hover.snap, hover.ray)
    history(scene, 'undo', tool)
    expect(tool.gestureInFlight()).toBe(false)
    click(scene, tool, 7.5, 3)
    expect(extent(scene, box)).toEqual([0, 1, 0, 1])
    scene.free()
  })

  it('Redo that moves the box: the next click leaves it where the redo put it', () => {
    const { scene, box } = setup()
    moveFive(scene, box)
    scene.scene_undo().free()
    const tool = moveTool(scene, box)
    click(scene, tool, 0.5, 3)
    history(scene, 'redo', tool)
    expect(tool.gestureInFlight()).toBe(false)
    click(scene, tool, 2.5, 3)
    expect(extent(scene, box)).toEqual([5, 6, 0, 1])
    scene.free()
  })
})

describe('Rotate: a history step during a rotation ends it', () => {
  it('Undo with the pivot and reference down: the next click rotates nothing', () => {
    const { scene, box } = setup()
    moveFive(scene, box)
    const tool = rotateTool(scene, box)
    click(scene, tool, 5, 3)
    click(scene, tool, 6, 3)
    history(scene, 'undo', tool)
    expect(tool.gestureInFlight()).toBe(false)
    click(scene, tool, 5, 4)
    expect(extent(scene, box)).toEqual([0, 1, 0, 1])
    scene.free()
  })

  it('Undo with only the pivot down: the old pivot is dropped', () => {
    const { scene, box } = setup()
    moveFive(scene, box)
    const tool = rotateTool(scene, box)
    click(scene, tool, 5, 3)
    history(scene, 'undo', tool)
    expect(tool.gestureInFlight()).toBe(false)
    click(scene, tool, 6, 3)
    click(scene, tool, 6, 4)
    expect(extent(scene, box)).toEqual([0, 1, 0, 1])
    scene.free()
  })
})

describe('Dimension: a history step during a dimension ends it', () => {
  const dimensionTool = (scene: Scene): DimensionTool =>
    new DimensionTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn())

  it('Undo after both points: the placing click creates no dimension at the old points', () => {
    const { scene, box } = setup()
    moveFive(scene, box)
    const tool = dimensionTool(scene)
    click(scene, tool, 5.1, 0.5)
    click(scene, tool, 5.9, 0.5)
    history(scene, 'undo', tool)
    expect(tool.capturingInput()).toBe(false)
    click(scene, tool, 5.5, 3)
    expect(Array.from(scene.annotation_ids())).toEqual([])
    expect(extent(scene, box)).toEqual([0, 1, 0, 1])
    scene.free()
  })

  it('Undo after the first point: the old point is dropped', () => {
    const { scene, box } = setup()
    moveFive(scene, box)
    const tool = dimensionTool(scene)
    click(scene, tool, 5.1, 0.5)
    history(scene, 'undo', tool)
    expect(tool.capturingInput()).toBe(false)
    click(scene, tool, 0.9, 0.5)
    click(scene, tool, 5.5, 3)
    expect(Array.from(scene.annotation_ids())).toEqual([])
    scene.free()
  })
})

describe('Dimension: a Delete of what the gesture holds ends it', () => {
  function rig() {
    const made = setup()
    const toast = vi.fn()
    const tool = new DimensionTool(made.scene as unknown as WasmScene, new THREE.Group(), vi.fn(), toast, vi.fn())
    return { ...made, tool, toast }
  }

  /** Delete as the Viewport does it: the kernel call, then the refresh that
   *  tells the tool the document changed. */
  function hostDelete(tool: object, run: () => void): void {
    run()
    ;(tool as { onDocumentChanged?(): void }).onDocumentChanged?.()
  }

  /** The next three clicks, on the slab, are a whole new dimension. */
  function expectFreshStart({ scene, tool, toast }: ReturnType<typeof rig>): void {
    click(scene, tool, 2, 3)
    click(scene, tool, 4, 3)
    click(scene, tool, 3, 4)
    expect(toast.mock.calls).toEqual([])
    const [dim, ...more] = Array.from(scene.annotation_ids())
    expect(more).toEqual([])
    expect(Array.from(scene.annotation_anchor_point(dim, 0)!)).toEqual([2, 3, 0.5])
    expect(Array.from(scene.annotation_anchor_point(dim, 1)!)).toEqual([4, 3, 0.5])
  }

  it('Delete of the first anchor', () => {
    const r = rig()
    click(r.scene, r.tool, 0.1, 0.5)
    hostDelete(r.tool, () => r.scene.delete_node(0, r.box))
    expect(r.tool.capturingInput()).toBe(false)
    expectFreshStart(r)
    r.scene.free()
  })

  it('Delete of an anchor with both points down', () => {
    const r = rig()
    click(r.scene, r.tool, 0.1, 0.5)
    click(r.scene, r.tool, 0.9, 0.5)
    hostDelete(r.tool, () => r.scene.delete_node(0, r.box))
    expect(r.tool.capturingInput()).toBe(false)
    expectFreshStart(r)
    r.scene.free()
  })

  it('Delete of the circle being dimensioned', () => {
    const r = rig()
    const { scene, tool } = r
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    const draft = scene.draft_begin_sketch(sketch, 'Circle')
    const at = (i: number): [number, number] => [9 + Math.cos((i / 24) * 2 * Math.PI), Math.sin((i / 24) * 2 * Math.PI)]
    scene.draft_begin_curve_with(draft, new Float64Array([9, 0, 0]), 1)
    for (let i = 0; i < 24; i++) {
      const [ax, ay] = at(i)
      const [bx, by] = at(i + 1)
      scene.draft_add_segment(draft, ax, ay, 0, bx, by, 0).free()
    }
    scene.draft_end_curve(draft)
    scene.draft_end(draft)
    const edge = scene.pick_sketch_edge(10, 0, 10, 0, 0, -1)
    if (edge === undefined) throw new Error('the click on the rim misses')
    tool.onPointerDown(
      { x: 10, y: 0, z: 0, kind: 'on-edge', elementKind: 'sketch-edge', sketch: edge.sketch(), element: edge.edge() },
      { origin: [10, 0, 10], direction: [0, 0, -1] },
    )
    expect(tool.capturingInput()).toBe(true)
    hostDelete(tool, () => scene.delete_sketch(sketch))
    expect(tool.capturingInput()).toBe(false)
    expectFreshStart(r)
    scene.free()
  })
})
