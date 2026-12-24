/**
 * What a gesture on loose lines leaves selected, and what it carries along.
 * Against the REAL compiled wasm kernel.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { commitSelectionTransform, duplicateSketchSelectionByAffineArray } from './transformSelection'
import { affineToFloat64, translationAffine } from './transformMath'
import { ctxGround, ctxOfPlane, draftRef, invalidatePlaneUnits, readPlaneUnits, segmentsOf } from './planeUnits'
import type { NodeRef } from '../panels/treeModel'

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

function draw(scene: Scene, lines: [P, P][]): void {
  const d = scene.draft_begin_ctx(ctxGround(), 'Line')
  for (const [a, b] of lines) scene.draft_add_segment(d, a[0], a[1], a[2], b[0], b[1], b[2]).free()
  scene.draft_end(d)
  invalidatePlaneUnits()
}

function edge(scene: Scene, ctx: string, a: P, b: P): NodeRef {
  invalidatePlaneUnits()
  const want = seg(a, b)
  for (const u of readPlaneUnits(ws(scene), ctx)?.units ?? []) {
    for (const e of u.edges) if (seg(e.a, e.b) === want) return draftRef('draft-edge', ctx, e.key)
  }
  throw new Error(`no edge ${want}`)
}

/** Two Ls, each lifted 1 m on its own, so each is its own sketch there. */
function twoLifted(): { scene: Scene; ctx: string } {
  const scene = new Scene()
  draw(scene, [[[0, 0, 0], [1, 0, 0]], [[1, 0, 0], [1, 1, 0]]])
  draw(scene, [[[3, 0, 0], [4, 0, 0]], [[4, 0, 0], [4, 1, 0]]])
  for (const x of [0, 3]) {
    const refs = [edge(scene, ctxGround(), [x, 0, 0], [x + 1, 0, 0]), edge(scene, ctxGround(), [x + 1, 0, 0], [x + 1, 1, 0])]
    commitSelectionTransform(ws(scene), refs, shift(0, 0, 1))
  }
  invalidatePlaneUnits()
  expect(scene.sketch_ids()).toHaveLength(2)
  return { scene, ctx: ctxOfPlane([0, 0, 1], [0, 0, 1]) as string }
}

const named = (refs: readonly NodeRef[]): string[] => refs.map((r) => ('key' in r ? `${r.kind}:${r.key}` : r.kind))

describe('the selection after copying out of plane from several sketches', () => {
  it('names each copied line once', () => {
    const { scene, ctx } = twoLifted()
    const refs = [edge(scene, ctx, [1, 0, 1], [1, 1, 1]), edge(scene, ctx, [4, 0, 1], [4, 1, 1])]
    const copies = duplicateSketchSelectionByAffineArray(ws(scene), refs, [shift(0, 0, 1)])
    expect(named(copies)).toHaveLength(2)
    expect(new Set(named(copies)).size).toBe(2)
  })

  it('names a whole copy and a loose one once each', () => {
    const { scene, ctx } = twoLifted()
    const refs = [
      edge(scene, ctx, [1, 0, 1], [1, 1, 1]),
      edge(scene, ctx, [3, 0, 1], [4, 0, 1]),
      edge(scene, ctx, [4, 0, 1], [4, 1, 1]),
    ]
    const copies = duplicateSketchSelectionByAffineArray(ws(scene), refs, [shift(0, 0, 1)])
    expect(new Set(named(copies)).size).toBe(named(copies).length)
    invalidatePlaneUnits()
    expect(copies.flatMap((r) => segmentsOf(ws(scene), r)).map(([a, b]) => seg(a, b)).sort()).toEqual(
      [seg([1, 0, 2], [1, 1, 2]), seg([3, 0, 2], [4, 0, 2]), seg([4, 0, 2], [4, 1, 2])].sort(),
    )
  })
})

describe('dimensions when some lines of a shape move', () => {
  function dimensioned(a: P, b: P): { scene: Scene; id: bigint } {
    const scene = new Scene()
    draw(scene, [[[0, 0, 0], [2, 0, 0]], [[2, 0, 0], [2, 1, 0]], [[2, 1, 0], [0, 1, 0]], [[0, 1, 0], [0, 0, 0]]])
    const id = scene.add_linear_dimension(
      -1, 0n, new Float64Array(a), -1, 0n, new Float64Array(b),
      new Float64Array([-0.5, 0, 0]), new Float64Array([0, 0, 0, 0, 0, 1]),
    )
    return { scene, id }
  }
  const ends = (scene: Scene, id: bigint): string =>
    seg(scene.annotation_anchor_point(id, 0)!, scene.annotation_anchor_point(id, 1)!)
  const moveTopAndBottom = (scene: Scene): void => {
    const refs = [edge(scene, ctxGround(), [0, 0, 0], [2, 0, 0]), edge(scene, ctxGround(), [2, 1, 0], [0, 1, 0])]
    commitSelectionTransform(ws(scene), refs, shift(5, 0))
  }

  it('takes the one on a side carried along by both its corners', () => {
    const { scene, id } = dimensioned([0, 0, 0], [0, 1, 0])
    moveTopAndBottom(scene)
    expect(ends(scene, id)).toBe(seg([5, 0, 0], [5, 1, 0]))
  })

  it('carries the one on a side that moves', () => {
    const { scene, id } = dimensioned([0, 0, 0], [2, 0, 0])
    moveTopAndBottom(scene)
    expect(ends(scene, id)).toBe(seg([5, 0, 0], [7, 0, 0]))
  })

  it('carries one measured between two moving sides along no staying line', () => {
    const { scene, id } = dimensioned([0, 0, 0], [2, 1, 0])
    moveTopAndBottom(scene)
    expect(ends(scene, id)).toBe(seg([5, 0, 0], [7, 1, 0]))
  })
})
