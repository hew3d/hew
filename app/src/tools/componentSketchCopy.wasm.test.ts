/**
 * Copying a shape drawn inside a component out of its plane adds the copy to
 * the component. Against the REAL compiled wasm kernel.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { duplicateSketchSelectionByAffineArray } from './transformSelection'
import { affineToFloat64, translationAffine } from './transformMath'
import { ctxOfPlane, draftRef, invalidatePlaneUnits, readPlaneUnits, segmentsOf } from './planeUnits'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

type P = [number, number, number]
const ws = (scene: Scene): WasmScene => scene as unknown as WasmScene
const shift = (x: number, y: number, z = 0): Float64Array => affineToFloat64(translationAffine(x, y, z))

function seg(a: ArrayLike<number>, b: ArrayLike<number>): string {
  const p = (v: ArrayLike<number>) => [v[0], v[1], v[2]].map((x) => (Math.round(x * 1e4) / 1e4 + 0).toFixed(4)).join(',')
  return [p(a), p(b)].sort().join(' | ')
}

/** An L drawn inside a component whose placement is 10 along +X. */
const L: [P, P][] = [[[0, 0, 0], [1, 0, 0]], [[1, 0, 0], [1, 1, 0]]]

function component(): { scene: Scene; ctx: string; inst: bigint; comp: bigint } {
  const scene = new Scene()
  const ground = ctxOfPlane([0, 0, 0], [0, 0, 1]) as string
  const d = scene.draft_begin_ctx(ground, 'Line')
  const square: P[] = [[5, 0, 0], [6, 0, 0], [6, 1, 0], [5, 1, 0]]
  square.forEach((a, i) => {
    const b = square[(i + 1) % 4]
    scene.draft_add_segment(d, a[0], a[1], a[2], b[0], b[1], b[2]).free()
  })
  scene.draft_end(d)
  const [sketch] = [...scene.sketch_ids()]
  const obj = scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
  const comp = scene.make_component(new Uint8Array([0]), new BigUint64Array([obj]))
  const [inst] = [...scene.instance_ids()]
  scene.transform_selection(new Uint8Array([2]), new BigUint64Array([inst]), new BigUint64Array(0), shift(10, 0))
  const ctx = ctxOfPlane([0, 0, 0], [0, 0, 1], inst) as string
  const d2 = scene.draft_begin_ctx(ctx, 'Line')
  for (const [a, b] of L) scene.draft_add_segment(d2, a[0] + 10, a[1], a[2], b[0] + 10, b[1], b[2]).free()
  scene.draft_end(d2)
  invalidatePlaneUnits()
  return { scene, ctx, inst, comp }
}

const inDefinition = (scene: Scene, comp: bigint): string[] =>
  [...scene.component_member_sketches(comp)]
    .flatMap((sk) => {
      const l = scene.sketch_lines(sk)
      const out: string[] = []
      for (let i = 0; i + 5 < l.length; i += 6) out.push(seg(l.slice(i, i + 3), l.slice(i + 3, i + 6)))
      return out
    })
    .sort()

const lifted = (z: number): string[] => L.map(([a, b]) => seg([a[0], a[1], z], [b[0], b[1], z]))

describe('copying a shape drawn inside a component out of its plane', () => {
  it('adds each copy to the component, selects it, and undoes in one step', () => {
    const { scene, ctx, comp } = component()
    const unit = readPlaneUnits(ws(scene), ctx)!.units[0]
    const depth = scene.undo_depth()
    const before = scene.state_hash()
    const copies = duplicateSketchSelectionByAffineArray(
      ws(scene), [draftRef('draft-island', ctx, unit.key)], [shift(0, 0, 1), shift(0, 0, 2)])
    expect(inDefinition(scene, comp)).toEqual([...lifted(0), ...lifted(1), ...lifted(2)].sort())
    expect(scene.sketch_ids()).toHaveLength(0) // nothing leaked into the world
    invalidatePlaneUnits()
    expect(copies.flatMap((r) => segmentsOf(ws(scene), r)).map(([a, b]) => seg(a, b)).sort()).toEqual(
      [1, 2].flatMap((z) => L.map(([a, b]) => seg([a[0] + 10, a[1], z], [b[0] + 10, b[1], z]))).sort(),
    )
    expect(scene.undo_depth()).toBe(depth + 1)
    scene.scene_undo().free()
    expect(scene.state_hash()).toBe(before)
  })

  it('keeps a drawn circle a true curve in the copy', () => {
    const { scene, inst, comp } = component()
    const ctx = ctxOfPlane([0, 0, 0], [0, 0, 1], inst) as string
    // Definition coordinates: a 0.5 m circle about (3, 3).
    const sketch = scene.begin_sketch_on_plane_in_instance(inst, 10, 0, 0, 0, 0, 1)
    const at = (i: number): P => [3 + 0.5 * Math.cos((i * Math.PI) / 6), 3 + 0.5 * Math.sin((i * Math.PI) / 6), 0]
    scene.sketch_begin_gesture(sketch)
    scene.sketch_begin_curve_with(sketch, 3, 3, 0, 0.5)
    for (let i = 0; i < 12; i++) {
      const [p, q] = [at(i), at((i + 1) % 12)]
      scene.sketch_add_segment(sketch, p[0], p[1], p[2], q[0], q[1], q[2]).free()
    }
    scene.sketch_end_curve(sketch)
    scene.sketch_end_gesture(sketch)
    invalidatePlaneUnits()
    const circle = readPlaneUnits(ws(scene), ctx)!.units.find((u) => u.edges.length > 2)!
    const before = new Set(scene.component_member_sketches(comp))
    duplicateSketchSelectionByAffineArray(ws(scene), [draftRef('draft-island', ctx, circle.key)], [shift(0, 0, 1)])
    const added = [...scene.component_member_sketches(comp)].filter((s) => !before.has(s))
    expect(added).toHaveLength(1)
    const edges = [...scene.sketch_island_ids(added[0])].flatMap((i) => [...scene.sketch_island_edges(added[0], i)])
    expect(edges).toHaveLength(circle.edges.length)
    const curves = new Set(edges.map((e) => scene.sketch_edge_curve(added[0], e)))
    expect(curves.size).toBe(1)
    const geom = scene.sketch_curve_geom(added[0], [...curves][0]!)!
    expect(geom[3]).toBeCloseTo(0.5, 9)
  })
})
