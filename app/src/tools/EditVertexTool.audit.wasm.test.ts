/**
 * Audit reproductions for EditVertexTool against the real compiled wasm
 * module.
 */
import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { EditVertexTool } from './EditVertexTool'
import { ctxOfPlane, invalidatePlaneUnits } from './planeUnits'
import { affineToFloat64, translationAffine } from './transformMath'
import type { EditContext, Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

type P = [number, number, number]
const down = (p: P): Ray => ({ origin: [p[0], p[1], 5], direction: [0, 0, -1] })
const snap = (p: P): Snap => ({ x: p[0], y: p[1], z: p[2], kind: 'endpoint' })

function setup(scene: Scene) {
  const onToast = vi.fn()
  const onCommit = vi.fn()
  invalidatePlaneUnits()
  const tool = new EditVertexTool(scene as unknown as WasmScene, new THREE.Group(), onCommit, onToast, vi.fn())
  const click = (p: P) => tool.onPointerDown(snap(p), down(p))
  return { tool, onToast, onCommit, click }
}

/** A closed rectangle on the ground, extruded 1. */
function box(scene: Scene, x0: number, x1: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const pts = [[x0, 0], [x1, 0], [x1, 1], [x0, 1]]
  pts.forEach((a, i) => {
    const b = pts[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  })
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

/** A line on the box top from its left edge to mid-face. */
function drawOnTop(scene: Scene, obj: bigint): void {
  const face = scene.pick_face(0.25, 0.25, 5, 0, 0, -1)!
  const d = scene.draft_begin_face(obj, face.face(), 'Line')
  face.free()
  scene.draft_add_segment(d, 0, 0.5, 1, 0.5, 0.5, 1).free()
  scene.draft_end(d)
}

/** `drawOnTop` for a box starting at `x0`. */
function drawOnBox(scene: Scene, obj: bigint, x0: number): void {
  const face = scene.pick_face(x0 + 0.25, 0.25, 5, 0, 0, -1)!
  const d = scene.draft_begin_face(obj, face.face(), 'Line')
  face.free()
  scene.draft_add_segment(d, x0, 0.5, 1, x0 + 0.5, 0.5, 1).free()
  scene.draft_end(d)
}

const codes = (onToast: ReturnType<typeof vi.fn>) => onToast.mock.calls.map((c) => String(c[1]))

describe('EditVertexTool audit (real kernel)', () => {
  // F8
  it('a point of a locked drawing says it is locked instead of "the model changed"', () => {
    const scene = new Scene()
    const obj = box(scene, 0, 1)
    drawOnTop(scene, obj)
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([obj]), true)
    const t = setup(scene)
    t.click([0.5, 0.5, 1])
    t.click([0.7, 0.7, 1])
    expect(codes(t.onToast)).not.toContain('UnknownVertex')
    expect([t.tool.statusHint(), ...t.onToast.mock.calls.map((c) => String(c[0]))].join(' ')).toMatch(/Locked/)
    scene.free()
  })

  // F9
  it('a point outside the open group is not picked up', () => {
    const scene = new Scene()
    const obj = box(scene, 0, 1)
    const ground = ctxOfPlane([0, 0, 0], [0, 0, 1]) as string
    const d = scene.draft_begin_ctx(ground, 'Line')
    scene.draft_add_segment(d, 3, 0, 0, 4, 0, 0).free()
    scene.draft_end(d)
    const group = scene.group_nodes(new Uint8Array([0]), new BigUint64Array([obj]))
    scene.open_group_session(group)
    const t = setup(scene)
    t.click([4, 0, 0])
    const picked = t.tool.snapConstraint() !== null
    t.click([4, 1, 0])
    expect(codes(t.onToast)).not.toContain('UnknownVertex')
    expect(picked).toBe(false)
    scene.free()
  })

  // F10
  it('a point drawn inside a placed component moves where it was clicked', () => {
    const scene = new Scene()
    const obj = box(scene, 5, 6)
    const comp = scene.make_component(new Uint8Array([0]), new BigUint64Array([obj]))
    const [inst] = [...scene.instance_ids()]
    scene.transform_selection(
      new Uint8Array([2]), new BigUint64Array([inst]), new BigUint64Array(0), affineToFloat64(translationAffine(10, 0, 0)),
    )
    const d = scene.draft_begin_ctx(ctxOfPlane([0, 0, 0], [0, 0, 1], inst) as string, 'Line')
    scene.draft_add_segment(d, 10, 0, 0, 11, 0, 0).free()
    scene.draft_end(d)
    scene.set_active_inference_instance(inst)
    const t = setup(scene)
    const context: EditContext = { kind: 'instance', id: inst, component: comp }
    ;(t.tool as { setEditContext?: (c: EditContext) => void }).setEditContext?.(context)
    t.click([11, 0, 0])
    t.click([11, 0.5, 0])
    expect(t.onToast.mock.calls.map((c) => String(c[0]))).toEqual([])
    expect(t.onCommit).toHaveBeenCalledTimes(1)
    const ys = [...scene.component_member_sketches(comp)].flatMap((s) => [...scene.sketch_lines(s)].filter((_, i) => i % 3 === 1))
    expect(Math.max(...ys)).toBeCloseTo(0.5, 6)
    scene.free()
  })

  // F23
  it('the visible face-drawing point wins over a hidden one beneath the solid', () => {
    const scene = new Scene()
    drawOnTop(scene, box(scene, 0, 1))
    const hidden = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    scene.sketch_add_segment(hidden, 0.53, 0.5, 0, 0.8, 0.5, 0)
    const t = setup(scene)
    t.click([0.52, 0.5, 1])
    expect(t.tool.snapConstraint()?.constraintPlane.point[2]).toBeCloseTo(1, 6)
    scene.free()
  })

  it('a point drawn on a component face is picked up through the placed instance', () => {
    const scene = new Scene()
    const obj = box(scene, 5, 6)
    drawOnBox(scene, obj, 5)
    scene.make_component(new Uint8Array([0]), new BigUint64Array([obj]))
    const [inst] = [...scene.instance_ids()]
    scene.transform_selection(
      new Uint8Array([2]), new BigUint64Array([inst]), new BigUint64Array(0), affineToFloat64(translationAffine(10, 0, 0)),
    )
    const t = setup(scene)
    t.tool.onPointerDown(snap([15.5, 0.5, 1]), down([15.5, 0.5, 1]))
    expect(t.tool.hasArmedGesture()).toBe(true)
    t.click([15.5, 0.7, 1])
    expect(t.onToast.mock.calls.map((c) => String(c[0]))).toEqual([])
    expect(t.onCommit).toHaveBeenCalledTimes(1)
    // The point is gone from where it was and listed where it was put.
    const again = setup(scene)
    again.click([15.5, 0.5, 1])
    expect(again.tool.hasArmedGesture()).toBe(false)
    again.click([15.5, 0.7, 1])
    expect(again.tool.hasArmedGesture()).toBe(true)
    scene.free()
  })

  it('a point on a locked instance says it is locked', () => {
    const scene = new Scene()
    const obj = box(scene, 5, 6)
    drawOnBox(scene, obj, 5)
    scene.make_component(new Uint8Array([0]), new BigUint64Array([obj]))
    const [inst] = [...scene.instance_ids()]
    scene.set_nodes_locked(new Uint8Array([2]), new BigUint64Array([inst]), true)
    const t = setup(scene)
    t.click([5.5, 0.5, 1])
    expect(t.tool.hasArmedGesture()).toBe(false)
    expect(t.onToast.mock.calls.map((c) => String(c[0])).join(' ')).toMatch(/Locked/)
    scene.free()
  })

  // A component holding a box and, beside it on the ground, a drawn square;
  // two copies. The square is on no face of either copy.
  function besideBox(pose = translationAffine(10, 0, 0)) {
    const scene = new Scene()
    const comp = scene.make_component(new Uint8Array([0]), new BigUint64Array([box(scene, 0, 1)]))
    const [inst] = [...scene.instance_ids()]
    const d = scene.draft_begin_ctx(ctxOfPlane([0, 0, 0], [0, 0, 1], inst) as string, 'Line')
    const pts = [[2, 0], [3, 0], [3, 1], [2, 1]]
    pts.forEach((a, i) => {
      const b = pts[(i + 1) % 4]
      scene.draft_add_segment(d, a[0], a[1], 0, b[0], b[1], 0).free()
    })
    scene.draft_end(d)
    const other = scene.place_instance(comp, affineToFloat64(pose))
    /** The drawn points, as the definition stores them. */
    const points = () => [...scene.component_member_sketches(comp)].flatMap((s) => {
      const l = scene.sketch_lines(s)
      return Array.from({ length: l.length / 3 }, (_, i) => [l[3 * i], l[3 * i + 1], l[3 * i + 2]])
    })
    const has = (x: number, y: number) => points().some((p) => Math.hypot(p[0] - x, p[1] - y, p[2]) < 1e-5)
    return { scene, comp, inst, other, has }
  }

  it('a point drawn beside a component\'s solid is dragged through either copy', () => {
    for (const x of [0, 10]) {
      const { scene, has } = besideBox()
      const t = setup(scene)
      t.click([x + 3, 1, 0])
      expect(t.tool.hasArmedGesture()).toBe(true)
      t.click([x + 3.5, 1.5, 0])
      expect(codes(t.onToast)).toEqual([])
      expect(t.onCommit).toHaveBeenCalledTimes(1)
      expect(has(3.5, 1.5)).toBe(true)
      expect(has(3, 1)).toBe(false)
      scene.free()
    }
  })

  it('a point of a component\'s drawing is picked through a turned and scaled copy', () => {
    // A quarter turn about +Z, twice the size, 20 along X.
    const { scene, has } = besideBox([0, -2, 0, 20, 2, 0, 0, 0, 0, 0, 2, 0])
    const t = setup(scene)
    // Local (3, 1) is shown at (18, 6); (3.5, 1.5) at (17, 7).
    t.click([18, 6, 0])
    t.click([17, 7, 0])
    expect(codes(t.onToast)).toEqual([])
    expect(has(3.5, 1.5)).toBe(true)
    scene.free()
  })

  it('a point of a hidden or out-of-group copy\'s drawing is not picked up', () => {
    const hidden = besideBox()
    hidden.scene.set_hidden(new BigUint64Array(0), new BigUint64Array([hidden.other]))
    const a = setup(hidden.scene)
    a.click([13, 1, 0])
    expect(a.tool.hasArmedGesture()).toBe(false)
    hidden.scene.free()

    const out = besideBox()
    const group = out.scene.group_nodes(new Uint8Array([0]), new BigUint64Array([box(out.scene, 30, 31)]))
    out.scene.open_group_session(group)
    const b = setup(out.scene)
    b.tool.setEditContext({ kind: 'group', id: group })
    b.click([13, 1, 0])
    expect(b.tool.hasArmedGesture()).toBe(false)
    expect(codes(b.onToast)).toEqual([])
    out.scene.free()
  })

  it('a point beside the solid of a locked component says it is locked', () => {
    const { scene, inst } = besideBox()
    scene.set_nodes_locked(new Uint8Array([2]), new BigUint64Array([inst]), true)
    const t = setup(scene)
    t.click([3, 1, 0])
    expect(t.tool.hasArmedGesture()).toBe(false)
    expect(t.onToast.mock.calls.map((c) => String(c[0])).join(' ')).toMatch(/locked/i)
    scene.free()
  })
})
