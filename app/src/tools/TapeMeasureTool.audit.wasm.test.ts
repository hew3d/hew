/**
 * Tape Measure audit oracles (area E), real compiled kernel.
 */
import { beforeAll, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { Scene } from '../wasm/pkg/wasm_api.js'
import { TapeMeasureTool } from './TapeMeasureTool'
import { initKernel, makeBox, makeCamera, makeRig, key, type V3 } from './endOnScaleTape.kit'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

beforeAll(initKernel)

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const snap = (o: Partial<Snap>): Snap => ({ x: 0, y: 0, z: 0, kind: 'ground', ...o })

function tape(scene: Scene) {
  const toast = vi.fn<(m: string) => void>()
  const readout = vi.fn()
  const armed = vi.fn()
  const tool = new TapeMeasureTool(
    scene as unknown as WasmScene, new THREE.Group(), vi.fn(), toast, readout, armed, vi.fn(), false,
  )
  return { tool, toast, readout, armed }
}

describe('Resize Model', () => {
  // E1
  it('moves dimensions and leader labels with the geometry', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 1)
    const at = (x: number) => new Float64Array([x, 0, 0])
    const dim = scene.add_linear_dimension(
      0, box, at(0), 0, box, at(1), new Float64Array([0, -0.5, 0]), new Float64Array([0, 0, 0, 0, 0, 1]), undefined,
    )
    const label = scene.add_leader_text(0, box, at(1), new Float64Array([0, -1, 0]), 'corner')
    scene.rescale_document(2)
    expect(Array.from(scene.annotation_anchor_point(dim, 1)!)).toEqual([2, 0, 0])
    expect(Array.from(scene.annotation_anchor_point(label, 0)!)).toEqual([2, 0, 0])
  })

  // E3 held: what resize does with locked objects is an open product decision.
  it.fails('with a locked object elsewhere, never offers a resize that then fails', () => {
    const scene = new Scene()
    const a = makeBox(scene, 0, 0, 1, 1, 1)
    const b = makeBox(scene, 3, 0, 4, 1, 1)
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([b]), true)
    const { tool, toast, armed } = tape(scene)
    tool.onPointerDown(snap({ x: 0, y: 0, z: 0, kind: 'endpoint', object: a }), RAY)
    tool.onPointerMove(snap({ x: 1, y: 0, z: 0, kind: 'endpoint', object: a }), RAY)
    for (const k of ['2', 'Enter']) tool.onKey({ key: k, preventDefault: () => {} } as unknown as KeyboardEvent)
    if (armed.mock.calls.length > 0) tool.confirmRescale(false)
    expect(toast.mock.calls.map((c) => c[0])).toEqual([])
  })
})

describe('Tape Measure guide from two clicks', () => {
  // E8
  it('is removed whole by one Undo', () => {
    const scene = new Scene()
    const { tool } = tape(scene)
    const depth = scene.undo_depth()
    tool.onPointerDown(snap({}), RAY)
    tool.onPointerMove(snap({ x: 2 }), RAY)
    tool.onPointerDown(snap({ x: 2 }), RAY)
    expect(scene.guide_ids().length).toBeGreaterThan(0)
    scene.scene_undo().free()
    expect(scene.guide_ids().length).toBe(0)
    expect(scene.undo_depth()).toBe(depth)
  })
})

describe('Tape Measure inside a moved, stretched component', () => {
  // E2
  it('puts the first point on the upright drawing where it is shown', () => {
    const rig = makeRig('parallel', makeCamera('parallel', [0, 50, 0], [0, 0, 1]))
    const { inst, comp } = stretchedDrawing(rig.scene)
    const { tool } = tape(rig.scene)
    tool.setEditContext({ kind: 'instance', id: inst, component: comp })
    const hover = (w: V3) => { const r = rig.resolveAt(tool, w); tool.onPointerMove(r.snap, r.ray) }
    const down = (w: V3) => { const r = rig.resolveAt(tool, w); tool.onPointerDown(r.snap, r.ray) }
    hover([0, 5, 0])
    down([0, 5, 0])
    const [first] = tool.getMovableEndpoints()!.points
    expect(first[1]).toBeCloseTo(5, 6)
    rig.free()
  })
})

/** A component whose definition holds an upright (red/blue) 1 x 1 square, its
 *  placement moved 5 m along green and stretched x2 along red, set as the
 *  in-context editing target. The square is shown at x 0..2, y 5, z 0..1. */
function stretchedDrawing(scene: Scene): { inst: bigint; comp: bigint } {
  const box = makeBox(scene, 20, 0, 21, 1, 1)
  const comp = scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
  const [inst] = [...scene.instance_ids()]
  const sk = scene.begin_sketch_on_plane_in_instance(inst, 0, 0, 0, 0, 1, 0)
  const c: V3[] = [[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sk, a[0], a[1], a[2], b[0], b[1], b[2])
  }
  scene.transform_instance(inst, new Float64Array([1, 0, 0, 0, 0, 1, 0, 5, 0, 0, 1, 0]))
  // Stretch red about the world origin: x' = 2x (the drawing starts at x = 0).
  scene.transform_instance(inst, new Float64Array([2, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]))
  scene.set_active_inference_instance(inst)
  return { inst, comp }
}
