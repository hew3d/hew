/**
 * A single drawn segment selected out of a series. Move and Rotate (in its
 * plane) keep its length and the lines meeting it STRETCH to follow,
 * SketchUp's way: a closed shape stays closed, its face follows. Scale, Flip, every copy, and
 * a move out of the plane act on that segment alone, detached at its ends,
 * as Delete does. Several selected segments act together and stay joined to
 * each other. Selecting the whole shape (`draft-island`) still takes the
 * whole shape. Against the REAL compiled wasm kernel.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import {
  buildNodePreview,
  commitSelectionTransform,
  duplicateSketchSelectionByAffineArray,
} from './transformSelection'
import { flipSelectionBounds, runFlip } from './FlipTool'
import { clipboardDrawing, cutTargets } from '../clipboard/drawingClipboard'
import { affineToFloat64, rotateAboutPivotAxis, translationAffine } from './transformMath'
import {
  ctxGround,
  ctxOfPlane,
  draftRef,
  invalidatePlaneUnits,
  readPlaneUnits,
  segmentsOf,
  detachedSketchIds,
  ctxOfSketchOnly,
} from './planeUnits'
import type { NodeRef } from '../panels/treeModel'
import * as THREE from 'three'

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

/** Draw `points` as one run of lines on the plane context `ctx`. */
function drawPath(scene: Scene, ctx: string, points: P[], closed = false): void {
  const d = scene.draft_begin_ctx(ctx, 'Line')
  const n = closed ? points.length : points.length - 1
  for (let i = 0; i < n; i++) {
    const a = points[i]
    const b = points[(i + 1) % points.length]
    scene.draft_add_segment(d, a[0], a[1], a[2], b[0], b[1], b[2]).free()
  }
  scene.draft_end(d)
}

/** One segment as an order-independent string. */
function seg(a: ArrayLike<number>, b: ArrayLike<number>): string {
  const p = (v: ArrayLike<number>) => [v[0], v[1], v[2]].map((x) => (Math.round(x * 1e4) / 1e4 + 0).toFixed(4)).join(',')
  return [p(a), p(b)].sort().join(' | ')
}
const segs = (list: readonly [P, P][]): string[] => list.map(([a, b]) => seg(a, b)).sort()

/** Every drawn segment in the document, whatever sketch or plane holds it. */
function allSegments(scene: Scene): string[] {
  invalidatePlaneUnits()
  const out: string[] = []
  for (const sketch of scene.sketch_ids()) {
    const l = scene.sketch_lines(sketch)
    for (let i = 0; i + 5 < l.length; i += 6) out.push(seg(l.slice(i, i + 3), l.slice(i + 3, i + 6)))
  }
  return out.sort()
}

/** The `draft-edge` ref (one click on one line) of segment `a`-`b`. */
function edge(scene: Scene, ctx: string, a: P, b: P): NodeRef {
  invalidatePlaneUnits()
  const want = seg(a, b)
  for (const u of readPlaneUnits(ws(scene), ctx)?.units ?? []) {
    for (const e of u.edges) if (seg(e.a, e.b) === want) return draftRef('draft-edge', ctx, e.key)
  }
  throw new Error(`no edge ${want}`)
}

/** The segments a returned selection stands for. */
function selected(scene: Scene, refs: readonly NodeRef[]): string[] {
  invalidatePlaneUnits()
  return [...new Set(refs.flatMap((r) => segs(segmentsOf(ws(scene), r))))].sort()
}

function path(): { scene: Scene; ctx: string } {
  const scene = new Scene()
  const ctx = ctxGround()
  drawPath(scene, ctx, [A, B, C, D])
  return { scene, ctx }
}

/** One undo step; undo and redo reproduce the states around it. */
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

const AB = seg(A, B)
const BC = seg(B, C)
const CD = seg(C, D)

describe('Move one segment of a series', () => {
  it('in plane: the segment moves, its neighbors stretch to follow, and it stays selected', () => {
    const { scene, ctx } = path()
    const ref = edge(scene, ctx, B, C)
    const after = oneStep(scene, () => commitSelectionTransform(ws(scene), [ref], shift(2, 1)))
    const moved = seg([3, 1, 0], [3, 2, 0])
    expect(allSegments(scene)).toEqual([seg(A, [3, 1, 0]), seg([3, 2, 0], D), moved].sort())
    expect(selected(scene, after)).toEqual([moved])
    // Still one shape: the stretched lines stay joined to the moved one.
    expect(readPlaneUnits(ws(scene), ctx)?.units.map((u) => u.edges.length)).toEqual([3])
  })

  it('out of plane: only that segment lifts off the ground', () => {
    const { scene, ctx } = path()
    const ref = edge(scene, ctx, B, C)
    const after = oneStep(scene, () => commitSelectionTransform(ws(scene), [ref], shift(0, 0, 1)))
    const moved = seg([1, 0, 1], [1, 1, 1])
    expect(allSegments(scene)).toEqual([AB, CD, moved].sort())
    expect(selected(scene, after)).toEqual([moved])
  })

  it('two adjacent selected segments move together; the next one stretches', () => {
    const { scene, ctx } = path()
    const refs = [edge(scene, ctx, A, B), edge(scene, ctx, B, C)]
    const after = oneStep(scene, () => commitSelectionTransform(ws(scene), refs, shift(0, 3)))
    const moved = [seg([0, 3, 0], [1, 3, 0]), seg([1, 3, 0], [1, 4, 0])]
    expect(allSegments(scene)).toEqual([seg([1, 4, 0], D), ...moved].sort())
    expect(selected(scene, after)).toEqual(moved.sort())
    expect(readPlaneUnits(ws(scene), ctx)?.units.map((u) => u.edges.length)).toEqual([3])
  })

  it('two adjacent selected segments lift together', () => {
    const { scene, ctx } = path()
    const refs = [edge(scene, ctx, A, B), edge(scene, ctx, B, C)]
    oneStep(scene, () => commitSelectionTransform(ws(scene), refs, shift(0, 0, 1)))
    expect(allSegments(scene)).toEqual([CD, seg([0, 0, 1], [1, 0, 1]), seg([1, 0, 1], [1, 1, 1])].sort())
  })

  it('two separate selected segments move; the one between them, both its ends moving, comes along', () => {
    const { scene, ctx } = path()
    const refs = [edge(scene, ctx, A, B), edge(scene, ctx, C, D)]
    oneStep(scene, () => commitSelectionTransform(ws(scene), refs, shift(0, 3)))
    expect(allSegments(scene)).toEqual(
      [seg([0, 3, 0], [1, 3, 0]), seg([1, 3, 0], [1, 4, 0]), seg([1, 4, 0], [2, 4, 0])].sort(),
    )
  })

  it('a side of a closed shape moved out: its neighbours stretch and the face grows with it', () => {
    const scene = new Scene()
    const ctx = ctxGround()
    const sq: P[] = [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]]
    drawPath(scene, ctx, sq, true)
    const ref = edge(scene, ctx, sq[1], sq[2])
    oneStep(scene, () => commitSelectionTransform(ws(scene), [ref], shift(2, 0)))
    expect(allSegments(scene)).toEqual(
      [seg(sq[0], [3, 0, 0]), seg([3, 0, 0], [3, 1, 0]), seg([3, 1, 0], sq[3]), seg(sq[3], sq[0])].sort(),
    )
    expect(readPlaneUnits(ws(scene), ctx)?.regions).toHaveLength(1)
  })

  it('selecting the whole shape still moves the whole shape', () => {
    const { scene, ctx } = path()
    invalidatePlaneUnits()
    const unit = readPlaneUnits(ws(scene), ctx)!.units[0]
    commitSelectionTransform(ws(scene), [draftRef('draft-island', ctx, unit.key)], shift(0, 3))
    expect(allSegments(scene)).toEqual(
      [seg([0, 3, 0], [1, 3, 0]), seg([1, 3, 0], [1, 4, 0]), seg([1, 4, 0], [2, 4, 0])].sort(),
    )
  })

  it('a segment selected together with its whole shape moves the whole shape once', () => {
    const { scene, ctx } = path()
    const one = edge(scene, ctx, B, C)
    const unit = readPlaneUnits(ws(scene), ctx)!.units[0]
    commitSelectionTransform(ws(scene), [one, draftRef('draft-island', ctx, unit.key)], shift(0, 3))
    expect(allSegments(scene)).toEqual(
      [seg([0, 3, 0], [1, 3, 0]), seg([1, 3, 0], [1, 4, 0]), seg([1, 4, 0], [2, 4, 0])].sort(),
    )
  })
})

describe('what stays selected afterwards', () => {
  it('turned about the corner it shares: still only that segment, and the next Move drags its neighbors along', () => {
    const { scene, ctx } = path()
    // About B: BC swings from +Y to -Y and stays touching AB at B.
    const turn = affineToFloat64(rotateAboutPivotAxis(1, 0, 0, 0, 0, 1, Math.PI))
    const after = commitSelectionTransform(ws(scene), [edge(scene, ctx, B, C)], turn, null, 'Rotate')
    const turned = seg(B, [1, -1, 0])
    expect(selected(scene, after)).toEqual([turned])
    commitSelectionTransform(ws(scene), after, shift(0, -1))
    expect(allSegments(scene)).toEqual([seg(A, [1, -1, 0]), seg([1, -2, 0], D), seg([1, -1, 0], [1, -2, 0])].sort())
  })

  it('landed across another segment: the pieces of the moved segment, nothing else', () => {
    const { scene, ctx } = path()
    // A second run below the path: its upright segment lands on x = 0.5,
    // from y = -0.5 to 0.5, crossing AB; the run's other segment stretches.
    drawPath(scene, ctx, [[0, -2, 0], [0.5, -2, 0], [0.5, -1, 0]])
    const after = commitSelectionTransform(ws(scene), [edge(scene, ctx, [0.5, -2, 0], [0.5, -1, 0])], shift(0, 1.5))
    expect(allSegments(scene)).toContain(seg([0, -2, 0], [0.5, -0.5, 0]))
    expect(selected(scene, after)).toEqual(
      [seg([0.5, -0.5, 0], [0.5, 0, 0]), seg([0.5, 0, 0], [0.5, 0.5, 0])].sort(),
    )
  })
})

describe('Rotate one segment of a series', () => {
  it('the segment turns at its own length, and its neighbors stretch to follow', () => {
    const { scene, ctx } = path()
    const ref = edge(scene, ctx, B, C)
    // A quarter turn about its own middle.
    const turn = affineToFloat64(rotateAboutPivotAxis(1, 0.5, 0, 0, 0, 1, Math.PI / 2))
    const after = oneStep(scene, () => commitSelectionTransform(ws(scene), [ref], turn, null, 'Rotate'))
    const turned = seg([1.5, 0.5, 0], [0.5, 0.5, 0])
    expect(allSegments(scene)).toEqual([seg(A, [1.5, 0.5, 0]), seg([0.5, 0.5, 0], D), turned].sort())
    expect(selected(scene, after)).toEqual([turned])
  })

  it('a closed shape stays closed and keeps its face', () => {
    const scene = new Scene()
    const ctx = ctxGround()
    drawPath(scene, ctx, [[0, 0, 0], [2, 0, 0], [2, 2, 0], [0, 2, 0]], true)
    const ref = edge(scene, ctx, [2, 0, 0], [2, 2, 0])
    // 30° about the side's own lower corner, which stays where it is.
    const turn = affineToFloat64(rotateAboutPivotAxis(2, 0, 0, 0, 0, 1, -Math.PI / 6))
    oneStep(scene, () => commitSelectionTransform(ws(scene), [ref], turn, null, 'Rotate'))
    const top: P = [3, Math.sqrt(3), 0]
    expect(allSegments(scene)).toEqual(
      [seg([0, 0, 0], [2, 0, 0]), seg([2, 0, 0], top), seg(top, [0, 2, 0]), seg([0, 2, 0], [0, 0, 0])].sort(),
    )
    expect(scene.sketch_regions(scene.sketch_ids()[0]).length).toBe(1)
  })
})

describe('Scale and Flip one segment of a series', () => {

  it('scales only the segment', () => {
    const { scene, ctx } = path()
    const ref = edge(scene, ctx, B, C)
    // Half size about the segment's own middle (1, 0.5).
    const half = new Float64Array([0.5, 0, 0, 0.5, 0, 0.5, 0, 0.25, 0, 0, 1, 0])
    oneStep(scene, () => commitSelectionTransform(ws(scene), [ref], half, null, 'Scale'))
    expect(allSegments(scene)).toEqual([AB, CD, seg([1, 0.25, 0], [1, 0.75, 0])].sort())
  })

  it('flips only the segment, about its own bounds', () => {
    const { scene, ctx } = path()
    const ref = edge(scene, ctx, A, B)
    const box = flipSelectionBounds(ws(scene), [ref])
    expect(box).toEqual({ min: [0, 0, 0], max: [1, 0, 0] })
    oneStep(scene, () => runFlip(ws(scene), [ref], [3, 0, 0], [1, 0, 0], 'none'))
    expect(allSegments(scene)).toEqual([BC, CD, seg([6, 0, 0], [5, 0, 0])].sort())
  })

  it('the drag ghost is the segment alone', () => {
    const { scene, ctx } = path()
    const preview = buildNodePreview(ws(scene), null, null, edge(scene, ctx, B, C)) as THREE.LineSegments
    expect(preview.geometry.getAttribute('position').count).toBe(2)
  })
})

describe('Copy one segment of a series', () => {
  it('in plane: adds a copy of that segment only', () => {
    const { scene, ctx } = path()
    const ref = edge(scene, ctx, B, C)
    const copies = oneStep(scene, () => duplicateSketchSelectionByAffineArray(ws(scene), [ref], [shift(3, 3)]))
    const copy = seg([4, 3, 0], [4, 4, 0])
    expect(allSegments(scene)).toEqual([AB, BC, CD, copy].sort())
    expect(selected(scene, copies)).toEqual([copy])
  })

  it('an array copies that segment at every step', () => {
    const { scene, ctx } = path()
    const ref = edge(scene, ctx, B, C)
    oneStep(scene, () => duplicateSketchSelectionByAffineArray(ws(scene), [ref], [shift(0, 3), shift(0, 6)]))
    expect(allSegments(scene)).toEqual(
      [AB, BC, CD, seg([1, 3, 0], [1, 4, 0]), seg([1, 6, 0], [1, 7, 0])].sort(),
    )
  })

  it('out of plane: copies that segment only', () => {
    const { scene, ctx } = path()
    const ref = edge(scene, ctx, B, C)
    const copies = oneStep(scene, () => duplicateSketchSelectionByAffineArray(ws(scene), [ref], [shift(0, 0, 1)]))
    const copy = seg([1, 0, 1], [1, 1, 1])
    expect(allSegments(scene)).toEqual([AB, BC, CD, copy].sort())
    expect(selected(scene, copies)).toEqual([copy])
  })

  it('Cmd/Ctrl+C takes the segment alone, and Cut deletes exactly it', () => {
    const { scene, ctx } = path()
    const ref = edge(scene, ctx, B, C)
    const named = clipboardDrawing(ws(scene), [ref])
    expect(JSON.parse(named.json)).toEqual([{ ctx, keys: [ref.key] }])
    expect(cutTargets(ws(scene), [ref])).toEqual([ref])
  })
})

describe('a side of a shape drawn on a solid face', () => {
  const T = 1
  const sq: P[] = [[0.2, 0.2, T], [0.6, 0.2, T], [0.6, 0.6, T], [0.2, 0.6, T]]
  /** A unit box with a square drawn on its top. */
  function box(): { scene: Scene; ctx: string } {
    const scene = new Scene()
    drawPath(scene, ctxGround(), [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0]], true)
    const [sketch] = [...scene.sketch_ids()]
    scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], T)
    const ctx = ctxOfPlane([0, 0, T], [0, 0, 1]) as string
    drawPath(scene, ctx, sq, true)
    invalidatePlaneUnits()
    return { scene, ctx }
  }
  const drawnOn = (scene: Scene, ctx: string): string[] => {
    invalidatePlaneUnits()
    return (readPlaneUnits(ws(scene), ctx)?.units ?? []).flatMap((u) => u.edges.map((e) => seg(e.a, e.b))).sort()
  }

  it('moves within the face, its neighbours stretching', () => {
    const { scene, ctx } = box()
    const ref = edge(scene, ctx, sq[1], sq[2])
    oneStep(scene, () => commitSelectionTransform(ws(scene), [ref], shift(0.2, 0)))
    expect(drawnOn(scene, ctx)).toEqual(
      [seg(sq[0], [0.8, 0.2, T]), seg([0.8, 0.2, T], [0.8, 0.6, T]), seg([0.8, 0.6, T], sq[3]), seg(sq[3], sq[0])].sort(),
    )
  })

  it('still cannot leave the face, and nothing changes', () => {
    const { scene, ctx } = box()
    const ref = edge(scene, ctx, sq[1], sq[2])
    const before = scene.state_hash()
    expect(() => commitSelectionTransform(ws(scene), [ref], shift(0, 0, 1))).toThrow(/NotInPlane|face's plane/)
    expect(scene.state_hash()).toBe(before)
  })
})

describe('inside a component', () => {
  /** The three-segment path drawn inside a component placed 10 along +X. */
  function component(): { scene: Scene; ctx: string; inst: bigint; comp: bigint } {
    const scene = new Scene()
    drawPath(scene, ctxGround(), [[5, 0, 0], [6, 0, 0], [6, 1, 0], [5, 1, 0]], true)
    const [sketch] = [...scene.sketch_ids()]
    const obj = scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
    const comp = scene.make_component(new Uint8Array([0]), new BigUint64Array([obj]))
    const [inst] = [...scene.instance_ids()]
    scene.transform_selection(new Uint8Array([2]), new BigUint64Array([inst]), new BigUint64Array(0), shift(10, 0))
    const ctx = ctxOfPlane([0, 0, 0], [0, 0, 1], inst) as string
    drawPath(scene, ctx, [A, B, C, D].map((p) => at(scene, inst, p)))
    return { scene, ctx, inst, comp }
  }
  /** The definition's drawing, in its own frame. */
  const inDefinition = (scene: Scene, comp: bigint): string[] =>
    [...scene.component_member_sketches(comp)]
      .flatMap((sk) => {
        const l = scene.sketch_lines(sk)
        const out: string[] = []
        for (let i = 0; i + 5 < l.length; i += 6) out.push(seg(l.slice(i, i + 3), l.slice(i + 3, i + 6)))
        return out
      })
      .sort()
  /** World point of a definition point of this placement. */
  const at = (scene: Scene, inst: bigint, p: P): P => {
    const m = scene.instance_pose(inst) as Float64Array
    return [p[0] + m[3], p[1] + m[7], p[2] + m[11]]
  }

  it('moves in plane, its neighbours stretching, and stays in the component', () => {
    const { scene, ctx, inst, comp } = component()
    const ref = edge(scene, ctx, at(scene, inst, B), at(scene, inst, C))
    expect(inDefinition(scene, comp)).toEqual([AB, BC, CD].sort())
    oneStep(scene, () => commitSelectionTransform(ws(scene), [ref], shift(2, 1), inst))
    expect(inDefinition(scene, comp)).toEqual([seg(A, [3, 1, 0]), seg([3, 2, 0], D), seg([3, 1, 0], [3, 2, 0])].sort())
    expect(scene.sketch_ids()).toHaveLength(0) // nothing leaked into the world
  })

  it('lifts out of plane, alone, and stays in the component', () => {
    const { scene, ctx, inst, comp } = component()
    const ref = edge(scene, ctx, at(scene, inst, B), at(scene, inst, C))
    oneStep(scene, () => commitSelectionTransform(ws(scene), [ref], shift(0, 0, 1), inst))
    expect(inDefinition(scene, comp)).toEqual([AB, CD, seg([1, 0, 1], [1, 1, 1])].sort())
    expect(scene.sketch_ids()).toHaveLength(0) // nothing leaked into the world
  })
})

describe('a detached shape', () => {
  /** The three-segment path drawn as a detached shape, with its own context. */
  function detached(): { scene: Scene; ctx: string } {
    const scene = new Scene()
    const d = scene.draft_begin_detached(ctxGround(), 'Line')
    for (const [a, b] of [[A, B], [B, C], [C, D]] as [P, P][]) {
      scene.draft_add_segment(d, a[0], a[1], a[2], b[0], b[1], b[2]).free()
    }
    scene.draft_end(d)
    invalidatePlaneUnits()
    const [sketch] = [...detachedSketchIds(ws(scene))]
    return { scene, ctx: ctxOfSketchOnly(sketch) }
  }

  it('moves one segment of it, its neighbours stretching', () => {
    const { scene, ctx } = detached()
    oneStep(scene, () => commitSelectionTransform(ws(scene), [edge(scene, ctx, B, C)], shift(2, 1)))
    expect(allSegments(scene)).toEqual([seg(A, [3, 1, 0]), seg([3, 2, 0], D), seg([3, 1, 0], [3, 2, 0])].sort())
  })

  it('copies one segment of it', () => {
    const { scene, ctx } = detached()
    oneStep(scene, () => duplicateSketchSelectionByAffineArray(ws(scene), [edge(scene, ctx, B, C)], [shift(3, 3)]))
    expect(allSegments(scene)).toEqual([AB, BC, CD, seg([4, 3, 0], [4, 4, 0])].sort())
  })
})
