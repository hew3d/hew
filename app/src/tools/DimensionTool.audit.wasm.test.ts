/**
 * Dimension audit oracles (area E), real compiled kernel.
 */
import { beforeAll, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { Scene } from '../wasm/pkg/wasm_api.js'
import { DimensionTool } from './DimensionTool'
import { initKernel, makeBox, makeCamera, makeRig, type V3 } from './endOnScaleTape.kit'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

beforeAll(initKernel)

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const snap = (o: Partial<Snap>): Snap => ({ x: 0, y: 0, z: 0, kind: 'ground', ...o })

function dimension(scene: Scene) {
  const toast = vi.fn()
  const tool = new DimensionTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), toast, vi.fn())
  return { tool, toast }
}

/** Move the placement 5 m along green, then stretch it x2 along red. */
function moveAndStretch(scene: Scene, inst: bigint): void {
  scene.transform_instance(inst, new Float64Array([1, 0, 0, 0, 0, 1, 0, 5, 0, 0, 1, 0]))
  scene.transform_instance(inst, new Float64Array([2, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]))
  scene.set_active_inference_instance(inst)
}

function component(scene: Scene): { box: bigint; inst: bigint; comp: bigint } {
  const box = makeBox(scene, 20, 0, 21, 1, 1)
  const comp = scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
  const [inst] = [...scene.instance_ids()]
  return { box, inst, comp }
}

describe('Dimension inside a component', () => {
  // E2
  it('measures an upright drawing where a moved, stretched placement shows it', () => {
    const rig = makeRig('parallel', makeCamera('parallel', [0, 50, 0], [0, 0, 1]))
    const scene = rig.scene
    const { inst, comp } = component(scene)
    const sk = scene.begin_sketch_on_plane_in_instance(inst, 0, 0, 0, 0, 1, 0)
    const c: V3[] = [[0, 0, 0], [1, 0, 0], [1, 0, 1], [0, 0, 1]]
    for (let i = 0; i < 4; i++) {
      const a = c[i]
      const b = c[(i + 1) % 4]
      scene.sketch_add_segment(sk, a[0], a[1], a[2], b[0], b[1], b[2])
    }
    moveAndStretch(scene, inst)
    const { tool } = dimension(scene)
    tool.setEditContext({ kind: 'instance', id: inst, component: comp })
    const hover = (w: V3) => { const r = rig.resolveAt(tool, w); tool.onPointerMove(r.snap, r.ray) }
    const down = (w: V3) => { const r = rig.resolveAt(tool, w); tool.onPointerDown(r.snap, r.ray) }
    hover([0, 5, 0]); down([0, 5, 0])
    hover([2, 5, 0]); down([2, 5, 0])
    hover([1, 5, -1]); down([1, 5, -1])
    const [dim] = [...scene.annotation_ids()]
    expect(dim).toBeDefined()
    for (const which of [0, 1]) expect(scene.annotation_anchor_point(dim, which)![1]).toBeCloseTo(5, 6)
    rig.free()
  })

  // E6
  it('dimensions a drawn circle of a stretched placement on the drawing, not at the definition', () => {
    const scene = new Scene()
    const { inst, comp } = component(scene)
    const sk = scene.begin_sketch_on_plane_in_instance(inst, 0, 0, 0, 0, 0, 1)
    const draft = scene.draft_begin_sketch(sk, 'Circle')
    const P = (i: number): V3 => [Math.cos((i / 24) * 2 * Math.PI), Math.sin((i / 24) * 2 * Math.PI), 0]
    scene.draft_begin_curve_with(draft, new Float64Array([0, 0, 0]), 1)
    for (let i = 0; i < 24; i++) {
      const a = P(i)
      const b = P(i + 1)
      scene.draft_add_segment(draft, a[0], a[1], a[2], b[0], b[1], b[2]).free()
    }
    scene.draft_end_curve(draft)
    scene.draft_end(draft)
    moveAndStretch(scene, inst)
    // Shown: an ellipse centred (0, 5, 0), half-widths 2 (red) and 1 (green).
    const [csk] = [...scene.component_member_sketches(comp)]
    const lines = scene.sketch_lines(csk)
    expect(lines.length).toBeGreaterThan(0)
    const { tool } = dimension(scene)
    tool.setEditContext({ kind: 'instance', id: inst, component: comp })
    const down: Ray = { origin: [2, 5, 10], direction: [0, 0, -1] }
    const edge = scene.pick_sketch_edge(2, 5, 10, 0, 0, -1)
    expect(edge).toBeDefined()
    const rim = snap({ x: 2, y: 5, kind: 'on-edge', elementKind: 'sketch-edge', sketch: edge!.sketch(), element: edge!.edge() })
    tool.onPointerDown(rim, down)
    tool.onPointerMove(snap({ x: 4, y: 7 }), RAY)
    tool.onPointerDown(snap({ x: 4, y: 7 }), RAY)
    for (const id of scene.annotation_ids()) {
      const p = scene.annotation_anchor_point(id, 0)!
      expect(p[1]).toBeGreaterThanOrEqual(4 - 1e-6)
    }
  })

  // E12 held: re-anchoring on session close is a kernel change.
  it.fails('made while editing a component follows the component after it is closed', () => {
    const scene = new Scene()
    const box = makeBox(scene, 0, 0, 1, 1, 1)
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
    const [inst] = [...scene.instance_ids()]
    scene.open_explode_session(inst)
    const [obj] = [...scene.object_ids()]
    const { tool } = dimension(scene)
    const corner = (x: number) => snap({ x, kind: 'endpoint', object: obj })
    tool.onPointerDown(corner(0), RAY)
    tool.onPointerDown(corner(1), RAY)
    tool.onPointerMove(snap({ x: 0.5, y: -1 }), RAY)
    tool.onPointerDown(snap({ x: 0.5, y: -1 }), RAY)
    scene.close_explode_session()
    const [dim] = [...scene.annotation_ids()]
    scene.transform_instance(inst, new Float64Array([1, 0, 0, 0, 0, 1, 0, 3, 0, 0, 1, 0]))
    expect(Array.from(scene.annotation_anchor_point(dim, 1)!)).toEqual([1, 3, 0])
  })
})

describe('Dimension offset', () => {
  // E22
  it('of 0.05 mm, above the smallest size Hew works to, is placed', () => {
    const scene = new Scene()
    const { tool, toast } = dimension(scene)
    tool.onPointerDown(snap({}), RAY)
    tool.onPointerDown(snap({ x: 0.001 }), RAY)
    tool.onPointerMove(snap({ x: 0.0005, y: 0.00005 }), RAY)
    tool.onPointerDown(snap({ x: 0.0005, y: 0.00005 }), RAY)
    expect(toast.mock.calls).toEqual([])
    expect(scene.annotation_ids().length).toBe(1)
  })
})
