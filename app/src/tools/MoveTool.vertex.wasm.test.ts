/**
 * Move on a drawn corner or line, against the REAL compiled wasm kernel: a
 * drag that would refuse adapts, a free corner leaves its plane, and a
 * drawing held to a solid's face shows blocked before the click.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { MoveTool } from './MoveTool'
import { affineToFloat64, translationAffine } from './transformMath'
import { StretchGhost, commitSelectionTransform, duplicateSketchSelection } from './transformSelection'
import { commitVertexMove, grabDrawingVertex } from './vertexDrag'
import type { Snap } from './types'
import type { Ray } from '../viewport/math'
import { ctxOfPlane, draftRef, invalidatePlaneUnits, readPlaneUnits } from './planeUnits'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

type P = [number, number, number]
const ws = (scene: Scene): WasmScene => scene as unknown as WasmScene
const down = (p: P): Ray => ({ origin: [p[0], p[1], p[2] + 5], direction: [0, 0, -1] })
const endpoint = (p: P): Snap => ({ x: p[0], y: p[1], z: p[2], kind: 'endpoint' })
const key = (k: string): KeyboardEvent =>
  ({ key: k, repeat: false, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

const GROUND = ctxOfPlane([0, 0, 0], [0, 0, 1]) as string
const TOP = ctxOfPlane([0, 0, 1], [0, 0, 1]) as string

function drawPath(scene: Scene, ctx: string, points: P[], closed = false): void {
  const d = scene.draft_begin_ctx(ctx, 'Line')
  const n = closed ? points.length : points.length - 1
  for (let i = 0; i < n; i++) {
    const a = points[i]
    const b = points[(i + 1) % points.length]
    scene.draft_add_segment(d, a[0], a[1], a[2], b[0], b[1], b[2]).free()
  }
  scene.draft_end(d)
  invalidatePlaneUnits()
}

function seg(a: ArrayLike<number>, b: ArrayLike<number>): string {
  const p = (v: ArrayLike<number>) => [v[0], v[1], v[2]].map((x) => (Math.round(x * 1e4) / 1e4 + 0).toFixed(3)).join(',')
  return [p(a), p(b)].sort().join(' | ')
}

/** The drawn segments listed on `ctx`. */
function drawn(scene: Scene, ctx: string): string[] {
  invalidatePlaneUnits()
  return (readPlaneUnits(ws(scene), ctx)?.units ?? []).flatMap((u) => u.edges.map((e) => seg(e.a, e.b))).sort()
}

/** Every free-sketch segment in the document. */
function sketched(scene: Scene): string[] {
  const out: string[] = []
  for (const sketch of scene.sketch_ids()) {
    const l = scene.sketch_lines(sketch)
    for (let i = 0; i + 5 < l.length; i += 6) out.push(seg(l.slice(i, i + 3), l.slice(i + 3, i + 6)))
  }
  return out.sort()
}

const segs = (list: [P, P][]): string[] => list.map(([a, b]) => seg(a, b)).sort()

const SQUARE: P[] = [[0, 0, 0], [2, 0, 0], [2, 2, 0], [0, 2, 0]]

function square(): Scene {
  const scene = new Scene()
  drawPath(scene, GROUND, SQUARE, true)
  return scene
}

/** A 4x4x1 box with a line on its top face from its left edge inward. */
function boxWithLine(): Scene {
  const scene = new Scene()
  drawPath(scene, GROUND, [[0, 0, 0], [4, 0, 0], [4, 4, 0], [0, 4, 0]], true)
  const sketch = scene.sketch_ids()[0]
  scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
  drawPath(scene, TOP, [[0, 2, 1], [2, 2, 1], [3, 3, 1]])
  return scene
}

function makeTool(scene: Scene) {
  const preview = new THREE.Group()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new MoveTool(ws(scene), preview, null, [], vi.fn(), onToast, onMeasurement)
  tool.setVertexHooks(() => invalidatePlaneUnits())
  const click = (p: P, snap: Snap = endpoint(p)) => tool.onPointerDown(snap, down(p))
  return { tool, preview, onToast, onMeasurement, click }
}

describe('Move a drawn corner', () => {
  it('the plain vertex move refuses both cases below', () => {
    const attempt = (scene: Scene, ctx: string, at: P, to: P) => () => {
      const d = scene.draft_begin_ctx(ctx, 'Move')
      try {
        scene.draft_move_vertex(d, at[0], at[1], at[2], to[0], to[1], to[2])
        scene.draft_end(d)
      } finally {
        scene.draft_cancel(d)
      }
    }
    expect(attempt(square(), GROUND, [2, 2, 0], [0, 2, 0])).toThrow(/DegenerateSegment/)
    expect(attempt(boxWithLine(), TOP, [0, 2, 1], [1, 1, 1])).toThrow(/DraftBoundaryEdgeTouched/)
  })

  it('onto its neighbor: the two weld instead of the kernel refusing', () => {
    const scene = square()
    const { click, onToast } = makeTool(scene)
    click([2, 2, 0])
    click([0, 2, 0])
    expect(onToast).not.toHaveBeenCalled()
    expect(sketched(scene)).toEqual(segs([[[0, 0, 0], [2, 0, 0]], [[2, 0, 0], [0, 2, 0]], [[0, 2, 0], [0, 0, 0]]]))
  })

  it('off its plane by an arrow lock: its lines go with it, as one undo step', () => {
    const scene = square()
    const { tool, click, onToast } = makeTool(scene)
    const before = scene.state_hash()
    const depth = scene.undo_depth()
    click([2, 2, 0])
    tool.onKey(key('ArrowUp'))
    click([2, 2, 1], { x: 2, y: 2, z: 1, kind: 'on-axis' })
    expect(onToast).not.toHaveBeenCalled()
    expect(sketched(scene)).toEqual(segs([
      [[0, 0, 0], [2, 0, 0]], [[0, 2, 0], [0, 0, 0]], [[2, 0, 0], [2, 2, 1]], [[0, 2, 0], [2, 2, 1]],
    ]))
    expect(scene.undo_depth()).toBe(depth + 1)
    scene.scene_undo().free()
    expect(scene.state_hash()).toBe(before)
  })

  it('a typed distance after the move redoes it at that distance', () => {
    const scene = square()
    const { tool, click } = makeTool(scene)
    click([2, 2, 0])
    click([3, 2, 0])
    for (const ch of '0.5') tool.onKey(key(ch))
    tool.onKey(key('Enter'))
    expect(sketched(scene)).toEqual(segs([
      [[0, 0, 0], [2, 0, 0]], [[2, 0, 0], [2.5, 2, 0]], [[2.5, 2, 0], [0, 2, 0]], [[0, 2, 0], [0, 0, 0]],
    ]))
  })

  it("on a solid's edge: the drawn line follows and the solid stays", () => {
    const scene = boxWithLine()
    const object = scene.object_ids()[0]
    const { click, onToast } = makeTool(scene)
    click([0, 2, 1])
    click([1, 1, 1])
    expect(onToast).not.toHaveBeenCalled()
    expect(drawn(scene, TOP)).toEqual(segs([[[1, 1, 1], [2, 2, 1]], [[2, 2, 1], [3, 3, 1]]]))
    expect(scene.object_ids()).toContain(object)
  })

  it("off a solid's face: blocked before the click, and in the typed readout", () => {
    const scene = boxWithLine()
    const { tool, click, onToast, onMeasurement } = makeTool(scene)
    const before = scene.state_hash()
    click([2, 2, 1])
    tool.onKey(key('ArrowUp'))
    const up: Snap = { x: 2, y: 2, z: 2, kind: 'on-axis' }
    tool.onPointerMove(up, down([2, 2, 2]))
    expect(tool.blockedReason()).not.toBeNull()
    expect(tool.hoverHint()).toBe(tool.blockedReason())
    click([2, 2, 2], up)
    for (const ch of '0.5') tool.onKey(key(ch))
    expect(onMeasurement.mock.calls.at(-1)?.[1]?.blocked?.code).toBe('NotInPlane')
    tool.onKey(key('Enter'))
    expect(onToast).not.toHaveBeenCalled()
    expect(scene.state_hash()).toBe(before)
    expect(tool.gestureInFlight()).toBe(true)
  })
})

describe('Move a drawn line', () => {
  /** A dimension along the square's left side, out to its left. */
  function leftDimension(scene: Scene): bigint {
    return scene.add_linear_dimension(
      -1, 0n, new Float64Array([0, 0, 0]), -1, 0n, new Float64Array([0, 2, 0]),
      new Float64Array([-0.5, 0, 0]), new Float64Array([-0.5, 0, 0, 0, 0, 1]), undefined,
    )
  }
  const ends = (scene: Scene, id: bigint) =>
    [0, 1].map((i) => Array.from(scene.annotation_anchor_point(id, i)!, (v) => Math.round(v * 1e4) / 1e4 + 0))

  it('a dimension on a line that stretches follows the corner that moves', () => {
    const scene = square()
    const dim = leftDimension(scene)
    const before = scene.state_hash()
    const depth = scene.undo_depth()
    commitSelectionTransform(ws(scene), [side(scene, GROUND, [2, 2, 0], [0, 2, 0])], affineToFloat64(translationAffine(-1, 1, 0)))
    expect(ends(scene, dim)).toEqual([[0, 0, 0], [-1, 3, 0]])
    // Still square to its line, and as far out.
    const o = scene.annotation_offset(dim)!
    expect(o[0] * -1 + o[1] * 3).toBeCloseTo(0, 9)
    expect(Math.hypot(o[0], o[1], o[2])).toBeCloseTo(0.5, 9)
    expect(scene.undo_depth()).toBe(depth + 1)
    scene.scene_undo().free()
    expect(scene.state_hash()).toBe(before)
  })

  it.each([
    ['on its plane', [0, 3, 0] as P, false],
    ['off its plane', [0, 2, 1] as P, true],
  ])('a dimension end on a corner dragged %s follows it, in the same undo step', (_, to, lift) => {
    const scene = square()
    const dim = leftDimension(scene)
    const before = scene.state_hash()
    const depth = scene.undo_depth()
    const { tool, click, onToast } = makeTool(scene)
    click([0, 2, 0])
    if (lift) tool.onKey(key('ArrowUp'))
    click(to, { x: to[0], y: to[1], z: to[2], kind: 'on-axis' })
    expect(onToast).not.toHaveBeenCalled()
    expect(ends(scene, dim)).toEqual([[0, 0, 0], to])
    expect(scene.undo_depth()).toBe(depth + 1)
    scene.scene_undo().free()
    expect(scene.state_hash()).toBe(before)
  })

  it('a typed distance that would leave the face stays red as the pointer moves', () => {
    const scene = boxWithLine()
    const { tool, click, onMeasurement } = makeTool(scene)
    click([2, 2, 1])
    tool.onKey(key('ArrowUp'))
    tool.onKey(key('1'))
    expect(onMeasurement.mock.calls.at(-1)?.[1]?.blocked?.code).toBe('NotInPlane')
    // The host replays the pointer after every captured key.
    tool.onPointerMove(endpoint([2, 2, 1]), down([2, 2, 1]))
    expect(onMeasurement.mock.calls.at(-1)?.[1]?.blocked?.code).toBe('NotInPlane')
  })

  it("previews a follower at a corner another plane's line runs through", () => {
    const scene = square()
    // A wall standing on the ground, its bottom edge along the square's top.
    const WALL = ctxOfPlane([0, 2, 0], [0, 1, 0]) as string
    drawPath(scene, WALL, [[2, 2, 0], [3, 2, 0], [3, 2, 1]])
    const top = readPlaneUnits(ws(scene), GROUND)!.units
      .flatMap((u) => u.edges)
      .find((e) => seg(e.a, e.b) === seg([0, 2, 0], [2, 2, 0]))!
    const ghost = StretchGhost.of(ws(scene), [draftRef('draft-edge', GROUND, top.key)])!
    expect(ghost).not.toBeNull()
    ghost.update(affineToFloat64(translationAffine(0, 1, 0)))
    expect(ghost.lines.geometry.drawRange.count).toBe(4)
  })

  function side(scene: Scene, ctx: string, a: P, b: P) {
    invalidatePlaneUnits()
    const e = (readPlaneUnits(ws(scene), ctx)?.units ?? []).flatMap((u) => u.edges).find((x) => seg(x.a, x.b) === seg(a, b))
    return draftRef('draft-edge', ctx, e!.key)
  }

  it('previews the lines that stretch with it', () => {
    const scene = square()
    const { tool, preview, click } = makeTool(scene)
    tool.setSelection([side(scene, GROUND, [2, 2, 0], [0, 2, 0])])
    click([2, 2, 0])
    tool.onPointerMove(endpoint([2, 3, 0]), down([2, 3, 0]))
    const lines = preview.children.filter((c): c is THREE.LineSegments => c instanceof THREE.LineSegments)
    const ghosted = lines.flatMap((l) => {
      const pos = l.geometry.getAttribute('position')
      const n = Math.min(pos.count, l.geometry.drawRange.count)
      return Array.from({ length: n / 2 }, (_, i) => seg(
        [pos.getX(2 * i), pos.getY(2 * i), pos.getZ(2 * i)],
        [pos.getX(2 * i + 1), pos.getY(2 * i + 1), pos.getZ(2 * i + 1)],
      ))
    })
    expect(ghosted).toContain(seg([2, 0, 0], [2, 3, 0]))
    expect(ghosted).toContain(seg([0, 0, 0], [0, 3, 0]))
  })

  it("off a solid's face: blocked before the click", () => {
    const scene = boxWithLine()
    const { tool, click, onToast } = makeTool(scene)
    tool.setSelection([side(scene, TOP, [2, 2, 1], [3, 3, 1])])
    const before = scene.state_hash()
    click([2, 2, 1])
    tool.onKey(key('ArrowUp'))
    expect(tool.snapConstraint()?.constraintPlane).toBeUndefined()
    click([2, 2, 2], { x: 2, y: 2, z: 2, kind: 'on-axis' })
    expect(tool.blockedReason()).not.toBeNull()
    expect(onToast).not.toHaveBeenCalled()
    expect(scene.state_hash()).toBe(before)
  })
})

// Less than 0.01 mm off a plane is on it: never blocked, never leaving it.
describe('a landing a hair off the plane', () => {
  const HAIR = 1e-6
  const zs = (scene: Scene) =>
    Array.from(scene.sketch_ids()).flatMap((s) => Array.from(scene.sketch_lines(s)).filter((_, i) => i % 3 === 2))
  const lineKey = (scene: Scene) => {
    invalidatePlaneUnits()
    const e = readPlaneUnits(ws(scene), TOP)!.units
      .flatMap((u) => u.edges)
      .find((x) => seg(x.a, x.b) === seg([2, 2, 1], [3, 3, 1]))!
    return draftRef('draft-edge', TOP, e.key)
  }

  it('a free corner stays on its plane and keeps its face', () => {
    const scene = square()
    const { click, onToast } = makeTool(scene)
    click([2, 2, 0])
    click([3, 3, HAIR])
    expect(onToast).not.toHaveBeenCalled()
    expect(zs(scene).every((z) => z === 0)).toBe(true)
    expect(scene.sketch_regions(scene.sketch_ids()[0])).toHaveLength(1)
  })

  it.each([HAIR, -HAIR])("a corner on a solid's face moves (%s off it)", (dz) => {
    const scene = boxWithLine()
    const { tool, click, onToast } = makeTool(scene)
    click([2, 2, 1])
    tool.onPointerMove(endpoint([2, 1, 1 + dz]), down([2, 1, 1]))
    expect(tool.blockedReason()).toBeNull()
    click([2, 1, 1 + dz])
    expect(onToast).not.toHaveBeenCalled()
    expect(drawn(scene, TOP)).toEqual(segs([[[0, 2, 1], [2, 1, 1]], [[2, 1, 1], [3, 3, 1]]]))
  })

  it('Edit Vertex lands on the plane', () => {
    const scene = boxWithLine()
    const grab = grabDrawingVertex(ws(scene), down([3, 3, 1]), { kind: 'top' })!
    commitVertexMove(ws(scene), grab, [3, 2, 1 + HAIR])
    expect(drawn(scene, TOP)).toEqual(segs([[[0, 2, 1], [2, 2, 1]], [[2, 2, 1], [3, 2, 1]]]))
  })

  it('a line moved on a face, its ghost the lines the move leaves', () => {
    const scene = boxWithLine()
    const line = lineKey(scene)
    const affine = affineToFloat64(translationAffine(0, -1, HAIR))
    const ghost = StretchGhost.of(ws(scene), [line])!
    ghost.update(affine)
    expect(ghost.lines.geometry.getAttribute('position').getZ(1)).toBe(1)
    commitSelectionTransform(ws(scene), [line], affine)
    expect(drawn(scene, TOP)).toEqual(segs([[[0, 2, 1], [2, 1, 1]], [[2, 1, 1], [3, 2, 1]]]))
  })

  it('a line of a free shape moved a hair off keeps the shape and its face', () => {
    const scene = square()
    invalidatePlaneUnits()
    const top = readPlaneUnits(ws(scene), GROUND)!.units
      .flatMap((u) => u.edges)
      .find((e) => seg(e.a, e.b) === seg([0, 2, 0], [2, 2, 0]))!
    commitSelectionTransform(
      ws(scene), [draftRef('draft-edge', GROUND, top.key)], affineToFloat64(translationAffine(0, 1, HAIR)),
    )
    expect(zs(scene).every((z) => z === 0)).toBe(true)
    expect(scene.sketch_regions(scene.sketch_ids()[0])).toHaveLength(1)
  })

  it('a line copied on a face', () => {
    const scene = boxWithLine()
    duplicateSketchSelection(ws(scene), [lineKey(scene)], [0, -1, HAIR])
    expect(drawn(scene, TOP)).toContain(seg([2, 1, 1], [3, 2, 1]))
  })
})
