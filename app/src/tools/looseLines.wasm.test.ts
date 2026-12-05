/**
 * Lines cut loose from their shape on the routes the drafting engine does
 * not take by itself: out of a detached shape, inside a component, and onto
 * the clipboard. Against the REAL compiled wasm kernel.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { commitSelectionTransform, duplicateSketchSelectionByAffineArray } from './transformSelection'
import { withClipboardDrawing, cutTargets } from '../clipboard/drawingClipboard'
import { affineToFloat64, rotateAboutPivotAxis, translationAffine } from './transformMath'
import {
  ctxGround,
  ctxOfPlane,
  ctxOfSketchOnly,
  detachedSketchIds,
  draftRef,
  invalidatePlaneUnits,
  readPlaneUnits,
  segmentsOf,
} from './planeUnits'
import { parseInsertResult } from './LibraryPlaceTool'
import type { NodeRef } from '../panels/treeModel'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

type P = [number, number, number]
const ws = (scene: Scene): WasmScene => scene as unknown as WasmScene
const shift = (x: number, y: number, z = 0): Float64Array => affineToFloat64(translationAffine(x, y, z))

const A: P = [0, 0, 0]
const B: P = [1, 0, 0]
const C: P = [1, 1, 0]
const D: P = [2, 1, 0]
const PATH: [P, P][] = [[A, B], [B, C], [C, D]]

function seg(a: ArrayLike<number>, b: ArrayLike<number>): string {
  const p = (v: ArrayLike<number>) => [v[0], v[1], v[2]].map((x) => (Math.round(x * 1e4) / 1e4 + 0).toFixed(4)).join(',')
  return [p(a), p(b)].sort().join(' | ')
}
const AB = seg(A, B)
const BC = seg(B, C)
const CD = seg(C, D)

function allSegments(scene: Scene): string[] {
  invalidatePlaneUnits()
  const out: string[] = []
  for (const sketch of scene.sketch_ids()) {
    const l = scene.sketch_lines(sketch)
    for (let i = 0; i + 5 < l.length; i += 6) out.push(seg(l.slice(i, i + 3), l.slice(i + 3, i + 6)))
  }
  return out.sort()
}

function edge(scene: Scene, ctx: string, a: P, b: P): NodeRef {
  invalidatePlaneUnits()
  const want = seg(a, b)
  for (const u of readPlaneUnits(ws(scene), ctx)?.units ?? []) {
    for (const e of u.edges) if (seg(e.a, e.b) === want) return draftRef('draft-edge', ctx, e.key)
  }
  throw new Error(`no edge ${want}`)
}

function selected(scene: Scene, refs: readonly NodeRef[]): string[] {
  invalidatePlaneUnits()
  return [...new Set(refs.flatMap((r) => segmentsOf(ws(scene), r).map(([a, b]) => seg(a, b))))].sort()
}

function oneStep<T>(scene: Scene, body: () => T): T {
  const depth = scene.undo_depth()
  const before = scene.state_hash()
  const out = body()
  const after = scene.state_hash()
  expect(scene.undo_depth()).toBe(depth + 1)
  scene.scene_undo().free()
  expect(scene.state_hash()).toBe(before)
  scene.scene_redo().free()
  expect(scene.state_hash()).toBe(after)
  invalidatePlaneUnits()
  return out
}

function draw(scene: Scene, d: bigint, lines: [P, P][]): void {
  for (const [a, b] of lines) scene.draft_add_segment(d, a[0], a[1], a[2], b[0], b[1], b[2]).free()
  scene.draft_end(d)
  invalidatePlaneUnits()
}

function detached(): { scene: Scene; ctx: string; sketch: bigint } {
  const scene = new Scene()
  draw(scene, scene.draft_begin_detached(ctxGround(), 'Line'), PATH)
  const [sketch] = [...detachedSketchIds(ws(scene))]
  return { scene, ctx: ctxOfSketchOnly(sketch), sketch }
}

describe('lines out of a detached shape', () => {
  it('lift alone, into a detached shape, and stay selected', () => {
    const { scene, ctx } = detached()
    const after = oneStep(scene, () => commitSelectionTransform(ws(scene), [edge(scene, ctx, B, C)], shift(0, 0, 1)))
    const moved = seg([1, 0, 1], [1, 1, 1])
    expect(allSegments(scene)).toEqual([AB, CD, moved].sort())
    expect(selected(scene, after)).toEqual([moved])
    expect(detachedSketchIds(ws(scene)).size).toBe(2)
  })

  it('copy alone out of plane', () => {
    const { scene, ctx } = detached()
    const copies = oneStep(scene, () =>
      duplicateSketchSelectionByAffineArray(ws(scene), [edge(scene, ctx, B, C)], [shift(0, 0, 1), shift(0, 0, 2)]))
    const made = [seg([1, 0, 1], [1, 1, 1]), seg([1, 0, 2], [1, 1, 2])]
    expect(allSegments(scene)).toEqual([AB, BC, CD, ...made].sort())
    expect(selected(scene, copies)).toEqual(made.sort())
  })

  it('go onto the clipboard alone, leaving no trace in the document', () => {
    const { scene, ctx } = detached()
    const ref = edge(scene, ctx, B, C)
    const hash = scene.state_hash()
    const depth = scene.undo_depth()
    const none = { kinds: new Uint8Array(0), ids: new BigUint64Array(0) }
    const { bytes, placement, shapes } = withClipboardDrawing(ws(scene), [ref], (named) => ({
      shapes: named.shapes,
      bytes: scene.extract_clipboard(none.kinds, none.ids, named.json, 'nonce'),
      placement: Float64Array.from(scene.extract_clipboard_placement(none.kinds, none.ids, named.json) as ArrayLike<number>),
    }))
    expect(shapes).toBe(1)
    expect(scene.state_hash()).toBe(hash)
    expect(scene.undo_depth()).toBe(depth)
    placement[3] += 4
    const result = parseInsertResult(scene.insert_item(bytes, placement, undefined, undefined, 'nonce'))
    expect(result.drawn).toHaveLength(1)
    expect(allSegments(scene)).toEqual([AB, BC, CD, seg([5, 0, 0], [5, 1, 0])].sort())
    expect(cutTargets(ws(scene), [edge(scene, ctx, B, C)])).toEqual([edge(scene, ctx, B, C)])
  })
})

describe('lines inside a component', () => {
  function component(): { scene: Scene; ctx: string; inst: bigint; comp: bigint } {
    const scene = new Scene()
    draw(scene, scene.draft_begin_ctx(ctxGround(), 'Line'),
      [[[5, 0, 0], [6, 0, 0]], [[6, 0, 0], [6, 1, 0]], [[6, 1, 0], [5, 1, 0]], [[5, 1, 0], [5, 0, 0]]])
    const [sketch] = [...scene.sketch_ids()]
    const obj = scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
    const comp = scene.make_component(new Uint8Array([0]), new BigUint64Array([obj]))
    const [inst] = [...scene.instance_ids()]
    // Placed turned a quarter about Z and 10 along +X.
    const pose = new Float64Array([0, -1, 0, 10, 1, 0, 0, 0, 0, 0, 1, 0])
    scene.transform_selection(new Uint8Array([2]), new BigUint64Array([inst]), new BigUint64Array(0), pose)
    const ctx = ctxOfPlane([0, 0, 0], [0, 0, 1], inst) as string
    draw(scene, scene.draft_begin_ctx(ctx, 'Line'), PATH.map(([a, b]) => [at(scene, inst, a), at(scene, inst, b)]))
    return { scene, ctx, inst, comp }
  }
  function at(scene: Scene, inst: bigint, p: P): P {
    const m = scene.instance_pose(inst) as Float64Array
    return [0, 4, 8].map((r) => m[r] * p[0] + m[r + 1] * p[1] + m[r + 2] * p[2] + m[r + 3]) as P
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

  it('lift alone out of a turned placement, and stay selected', () => {
    const { scene, ctx, inst, comp } = component()
    const ref = edge(scene, ctx, at(scene, inst, B), at(scene, inst, C))
    const after = oneStep(scene, () => commitSelectionTransform(ws(scene), [ref], shift(0, 0, 1), inst))
    expect(inDefinition(scene, comp)).toEqual([AB, CD, seg([1, 0, 1], [1, 1, 1])].sort())
    expect(selected(scene, after)).toEqual([seg(at(scene, inst, [1, 0, 1]), at(scene, inst, [1, 1, 1]))])
  })

  for (const [name, dz] of [['in plane', 0], ['out of plane', 1]] as const) {
    it(`copy alone ${name}, staying in the component`, () => {
      const { scene, ctx, inst, comp } = component()
      const ref = edge(scene, ctx, at(scene, inst, B), at(scene, inst, C))
      // World +Y is the definition's +X under this placement.
      const copies = oneStep(scene, () =>
        duplicateSketchSelectionByAffineArray(ws(scene), [ref], [shift(0, 3, dz)]))
      const made = seg([4, 0, dz], [4, 1, dz])
      expect(inDefinition(scene, comp)).toEqual([AB, BC, CD, made].sort())
      expect(selected(scene, copies)).toEqual([seg(at(scene, inst, [4, 0, dz]), at(scene, inst, [4, 1, dz]))])
      expect(scene.sketch_ids()).toHaveLength(0)
    })
  }
})

describe('lines of a plain drawing leaving the plane', () => {
  function path(): { scene: Scene; ctx: string } {
    const scene = new Scene()
    draw(scene, scene.draft_begin_ctx(ctxGround(), 'Line'), PATH)
    return { scene, ctx: ctxGround() }
  }

  it('turn upright about the corner they share without leaving anything behind', () => {
    const { scene, ctx } = path()
    // About the X axis through B: BC stands up from B.
    const turn = affineToFloat64(rotateAboutPivotAxis(1, 0, 0, 1, 0, 0, Math.PI / 2))
    const after = oneStep(scene, () => commitSelectionTransform(ws(scene), [edge(scene, ctx, B, C)], turn, null, 'Rotate'))
    const up = seg(B, [1, 0, 1])
    expect(allSegments(scene)).toEqual([AB, CD, up].sort())
    expect(selected(scene, after)).toEqual([up])
  })

  it('an array out of plane copies them at every step', () => {
    const { scene, ctx } = path()
    const copies = oneStep(scene, () =>
      duplicateSketchSelectionByAffineArray(ws(scene), [edge(scene, ctx, B, C)], [shift(0, 0, 1), shift(0, 0, 2)]))
    const made = [seg([1, 0, 1], [1, 1, 1]), seg([1, 0, 2], [1, 1, 2])]
    expect(allSegments(scene)).toEqual([AB, BC, CD, ...made].sort())
    expect(selected(scene, copies)).toEqual(made.sort())
  })

  it('an array landing across the originals still copies only them', () => {
    const { scene, ctx } = path()
    const copies = oneStep(scene, () =>
      duplicateSketchSelectionByAffineArray(ws(scene), [edge(scene, ctx, B, C)], [shift(-0.5, -0.5), shift(-1, -1)]))
    // The first copy crosses AB; the second runs along x = 0 from y = -1 to 0.
    expect(selected(scene, copies)).toEqual(
      [seg([0.5, -0.5, 0], [0.5, 0, 0]), seg([0.5, 0, 0], [0.5, 0.5, 0]), seg([0, -1, 0], A)].sort(),
    )
    expect(allSegments(scene)).toHaveLength(3 + 3 + 1)
  })

  it('takes one stretch of a stored line another sketch crosses', () => {
    const scene = new Scene()
    draw(scene, scene.draft_begin_ctx(ctxGround(), 'Line'), PATH)
    // A second sketch, drawn above and brought down across BC's middle.
    const up = ctxOfPlane([0, 0, 1], [0, 0, 1]) as string
    draw(scene, scene.draft_begin_ctx(up, 'Line'), [[[0.5, 0.5, 1], [1.5, 0.5, 1]]])
    const high = [...scene.sketch_ids()][1]
    scene.transform_sketch(high, shift(0, 0, -1))
    const ref = edge(scene, ctxGround(), B, [1, 0.5, 0])
    const after = oneStep(scene, () => commitSelectionTransform(ws(scene), [ref], shift(0, 0, 1)))
    const moved = seg([1, 0, 1], [1, 0.5, 1])
    expect(allSegments(scene)).toEqual(
      [AB, CD, seg([1, 0.5, 0], C), seg([0.5, 0.5, 0], [1.5, 0.5, 0]), moved].sort(),
    )
    expect(selected(scene, after)).toEqual([moved])
  })
})
