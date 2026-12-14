/**
 * Lines leaving their plane inside a component: they land exactly under any
 * placement, keep true curves, and keep the drawing's tags and imported mark. Against the REAL compiled wasm kernel.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { crc32 } from 'node:zlib'
import { beforeAll, describe, expect, it } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { commitSelectionTransform, duplicateSketchSelectionByAffineArray } from './transformSelection'
import { affineToFloat64, translationAffine } from './transformMath'
import { ctxOfPlane, draftRef, invalidatePlaneUnits, readPlaneUnits } from './planeUnits'
import type { NodeRef } from '../panels/treeModel'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

type P = [number, number, number]
const ws = (scene: Scene): WasmScene => scene as unknown as WasmScene
const shift = (x: number, y: number, z = 0): Float64Array => affineToFloat64(translationAffine(x, y, z))
const STRETCH_X = new Float64Array([2, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0])

function seg(a: ArrayLike<number>, b: ArrayLike<number>): string {
  const p = (v: ArrayLike<number>) => [v[0], v[1], v[2]].map((x) => (Math.round(x * 1e4) / 1e4 + 0).toFixed(4)).join(',')
  return [p(a), p(b)].sort().join(' | ')
}

function draw(scene: Scene, ctx: string, lines: [P, P][]): void {
  const d = scene.draft_begin_ctx(ctx, 'Line')
  for (const [a, b] of lines) scene.draft_add_segment(d, a[0], a[1], a[2], b[0], b[1], b[2]).free()
  scene.draft_end(d)
  invalidatePlaneUnits()
}

/** A scene holding one component (a box well clear of the drawing), placed
 *  as it was made. */
function boxComponent(): { scene: Scene; inst: bigint; comp: bigint } {
  const scene = new Scene()
  const ground = ctxOfPlane([0, 0, 0], [0, 0, 1]) as string
  draw(scene, ground, [[[20, 0, 0], [21, 0, 0]], [[21, 0, 0], [21, 1, 0]], [[21, 1, 0], [20, 1, 0]], [[20, 1, 0], [20, 0, 0]]])
  const [sketch] = [...scene.sketch_ids()]
  const obj = scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
  const comp = scene.make_component(new Uint8Array([0]), new BigUint64Array([obj]))
  const [inst] = [...scene.instance_ids()]
  invalidatePlaneUnits()
  return { scene, inst, comp }
}

/** The definition's drawn segments, in definition coordinates. */
const inDefinition = (scene: Scene, comp: bigint): string[] =>
  [...scene.component_member_sketches(comp)]
    .flatMap((sk) => {
      const l = scene.sketch_lines(sk)
      const out: string[] = []
      for (let i = 0; i + 5 < l.length; i += 6) out.push(seg(l.slice(i, i + 3), l.slice(i + 3, i + 6)))
      return out
    })
    .sort()

function edge(scene: Scene, ctx: string, a: P, b: P): NodeRef {
  invalidatePlaneUnits()
  const want = seg(a, b)
  for (const u of readPlaneUnits(ws(scene), ctx)?.units ?? []) {
    for (const e of u.edges) if (seg(e.a, e.b) === want) return draftRef('draft-edge', ctx, e.key)
  }
  throw new Error(`no edge ${want}`)
}

// ── A saved document, edited the way an import would leave it ───────────────

interface Manifest {
  sketches: { owner?: number; tags?: string[][]; imported?: boolean; vertices: { p: number[] }[] }[]
}

/** The entries of a Hew file (a zip whose entries are all stored). */
function entries(bytes: Uint8Array): [string, Buffer][] {
  const buf = Buffer.from(bytes)
  const out: [string, Buffer][] = []
  let at = 0
  while (buf.readUInt32LE(at) === 0x04034b50) {
    if (buf.readUInt16LE(at + 8) !== 0) throw new Error('expected a stored entry')
    const size = buf.readUInt32LE(at + 18)
    const name = buf.readUInt16LE(at + 26)
    const start = at + 30 + name + buf.readUInt16LE(at + 28)
    out.push([buf.toString('utf8', at + 30, at + 30 + name), buf.subarray(start, start + size)])
    at = start + size
  }
  return out
}

function zip(files: readonly [string, Buffer][]): Uint8Array {
  const body: Buffer[] = []
  const directory: Buffer[] = []
  let offset = 0
  for (const [name, data] of files) {
    const local = Buffer.alloc(30)
    local.writeUInt32LE(0x04034b50, 0)
    local.writeUInt16LE(20, 4)
    local.writeUInt16LE(0x21, 12)
    local.writeUInt32LE(crc32(data), 14)
    local.writeUInt32LE(data.length, 18)
    local.writeUInt32LE(data.length, 22)
    local.writeUInt16LE(Buffer.byteLength(name), 26)
    const central = Buffer.alloc(46)
    central.writeUInt32LE(0x02014b50, 0)
    central.writeUInt16LE(20, 4)
    local.copy(central, 6, 4, 30)
    central.writeUInt32LE(offset, 42)
    body.push(local, Buffer.from(name), data)
    directory.push(central, Buffer.from(name))
    offset += 30 + Buffer.byteLength(name) + data.length
  }
  const end = Buffer.alloc(22)
  const size = directory.reduce((n, b) => n + b.length, 0)
  end.writeUInt32LE(0x06054b50, 0)
  end.writeUInt16LE(files.length, 8)
  end.writeUInt16LE(files.length, 10)
  end.writeUInt32LE(size, 12)
  end.writeUInt32LE(offset, 16)
  return new Uint8Array(Buffer.concat([...body, ...directory, end]))
}

const manifestOf = (scene: Scene): Manifest =>
  JSON.parse(entries(scene.save()).find(([n]) => n === 'manifest.json')![1].toString('utf8')) as Manifest

/** The imported mark of each saved definition sketch with a point at (x, *, z). */
const manifestSketchesAt = (scene: Scene, x: number, z: number): boolean[] =>
  manifestOf(scene)
    .sketches.filter((s) => s.owner !== undefined && s.vertices.some((v) => v.p[0] === x && v.p[2] === z))
    .map((s) => s.imported ?? false)

/** `scene` saved and reopened with its definition drawing marked as a file
 *  from another program would have it. */
function reopened(scene: Scene, mark: 'tags' | 'imported'): { scene: Scene; inst: bigint; comp: bigint } {
  if (mark === 'tags') scene.set_tag_hidden('Walls', false)
  const files = entries(scene.save()).map(([name, data]): [string, Buffer] => {
    if (name !== 'manifest.json') return [name, data]
    const manifest = JSON.parse(data.toString('utf8')) as Manifest
    for (const s of manifest.sketches) {
      if (s.owner === undefined) continue
      if (mark === 'tags') s.tags = [['Walls']]
      else s.imported = true
    }
    return [name, Buffer.from(JSON.stringify(manifest))]
  })
  const next = new Scene()
  next.load(zip(files))
  invalidatePlaneUnits()
  const [inst] = [...next.instance_ids()]
  return { scene: next, inst, comp: next.instance_def(inst)! }
}

// An L, and a square well apart from it, in one definition sketch.
const L: [P, P][] = [[[0, 0, 0], [1, 0, 0]], [[1, 0, 0], [1, 1, 0]]]
const SQUARE: [P, P][] = [[[3, 0, 0], [4, 0, 0]], [[4, 0, 0], [4, 1, 0]], [[4, 1, 0], [3, 1, 0]], [[3, 1, 0], [3, 0, 0]]]

function marked(mark: 'tags' | 'imported') {
  const made = boxComponent()
  draw(made.scene, ctxOfPlane([0, 0, 0], [0, 0, 1], made.inst) as string, [...L, ...SQUARE])
  const opened = reopened(made.scene, mark)
  return { ...opened, ctx: ctxOfPlane([0, 0, 0], [0, 0, 1], opened.inst) as string }
}

const marks = (scene: Scene): string[] =>
  manifestOf(scene)
    .sketches.filter((s) => s.owner !== undefined)
    .map((s) => JSON.stringify([s.tags ?? [], s.imported ?? false]))

describe('lines leaving the plane of a tagged drawing inside a component', () => {
  const kept = JSON.stringify([[['Walls']], false])

  it('one line of a shape moves alone, and both sketches keep the tags', () => {
    const { scene, ctx, inst, comp } = marked('tags')
    expect(marks(scene)).toEqual([kept])
    const ref = edge(scene, ctx, [1, 0, 0], [1, 1, 0])
    commitSelectionTransform(ws(scene), [ref], shift(0, 0, 1), inst)
    expect(inDefinition(scene, comp)).toContain(seg([1, 0, 1], [1, 1, 1]))
    expect(marks(scene)).toEqual([kept, kept])
  })

  it('a whole shape with one line of another moves, and every sketch keeps the tags', () => {
    const { scene, ctx, inst, comp } = marked('tags')
    const square = SQUARE.map(([a, b]) => edge(scene, ctx, a, b))
    const line = edge(scene, ctx, [1, 0, 0], [1, 1, 0])
    commitSelectionTransform(ws(scene), [...square, line], shift(0, 0, 1), inst)
    expect(inDefinition(scene, comp)).toContain(seg([1, 0, 1], [1, 1, 1]))
    for (const m of marks(scene)) expect(m).toBe(kept)
  })

  it('a copy of one line out of the plane keeps the tags and stays in the component', () => {
    const { scene, ctx, comp } = marked('tags')
    const ref = edge(scene, ctx, [1, 0, 0], [1, 1, 0])
    duplicateSketchSelectionByAffineArray(ws(scene), [ref], [shift(0, 0, 1)])
    expect(inDefinition(scene, comp)).toContain(seg([1, 0, 1], [1, 1, 1]))
    expect(inDefinition(scene, comp)).toContain(seg([1, 0, 0], [1, 1, 0]))
    for (const m of marks(scene)) expect(m).toBe(kept)
  })

  it('whole shapes still move, and keep the tags', () => {
    const { scene, ctx, inst, comp } = marked('tags')
    const refs = L.map(([a, b]) => edge(scene, ctx, a, b))
    commitSelectionTransform(ws(scene), refs, shift(0, 0, 1), inst)
    expect(inDefinition(scene, comp)).toContain(seg([1, 0, 1], [1, 1, 1]))
    expect(marks(scene)).toEqual([kept, kept])
  })

  it('one line still moves within the plane, and keeps the tags', () => {
    const { scene, ctx, inst, comp } = marked('tags')
    commitSelectionTransform(ws(scene), [edge(scene, ctx, [1, 0, 0], [1, 1, 0])], shift(0.5, 0), inst)
    expect(inDefinition(scene, comp)).toContain(seg([1.5, 0, 0], [1.5, 1, 0]))
    for (const m of marks(scene)) expect(m).toContain('Walls')
  })
})

describe('a whole shape and one line of another leaving the plane inside a component', () => {
  it('moves the whole shape as itself, keeping its imported mark', () => {
    const { scene, ctx, inst, comp } = marked('imported')
    const square = SQUARE.map(([a, b]) => edge(scene, ctx, a, b))
    const line = edge(scene, ctx, [1, 0, 0], [1, 1, 0])
    const depth = scene.undo_depth()
    commitSelectionTransform(ws(scene), [...square, line], shift(0, 0, 1), inst)
    const up = (p: P): P => [p[0], p[1], 1]
    expect(inDefinition(scene, comp)).toEqual(
      [seg(...L[0]), seg(up(L[1][0]), up(L[1][1])), ...SQUARE.map(([a, b]) => seg(up(a), up(b)))].sort(),
    )
    const squareSketch = manifestSketchesAt(scene, 4, 1)
    expect(squareSketch).toEqual([true])
    expect(manifestSketchesAt(scene, 1, 1).every((imported) => imported)).toBe(true)
    expect(scene.undo_depth()).toBe(depth + 1)
  })
})

describe('lines leaving a plane inside an unevenly scaled component', () => {
  it('land exactly where they are sent from a tilted plane', () => {
    const { scene, inst, comp } = boxComponent()
    scene.transform_selection(new Uint8Array([2]), new BigUint64Array([inst]), new BigUint64Array(0), STRETCH_X)
    const r = Math.SQRT1_2
    const ctx = ctxOfPlane([0, 0, 0], [r, 0, r], inst) as string
    draw(scene, ctx, [[[0, 0, 0], [1, 0, -1]], [[1, 0, -1], [1, 1, -1]]])
    commitSelectionTransform(ws(scene), [edge(scene, ctx, [1, 0, -1], [1, 1, -1])], shift(0, 3, 0.5), inst)
    // Definition coordinates: world X halved.
    expect(inDefinition(scene, comp)).toEqual(
      [seg([0, 0, 0], [0.5, 0, -1]), seg([0.5, 3, -0.5], [0.5, 4, -0.5])].sort(),
    )
  })

  it('keep a circle a true curve', () => {
    const { scene, inst, comp } = boxComponent()
    // Definition coordinates: a 0.5 m circle about (3, 3), and an L in the
    // same sketch.
    const sketch = scene.begin_sketch_on_plane_in_instance(inst, 0, 0, 0, 0, 0, 1)
    const at = (i: number): P => [3 + 0.5 * Math.cos((i * Math.PI) / 6), 3 + 0.5 * Math.sin((i * Math.PI) / 6), 0]
    const add = (a: P, b: P) => scene.sketch_add_segment(sketch, a[0], a[1], a[2], b[0], b[1], b[2]).free()
    scene.sketch_begin_gesture(sketch)
    scene.sketch_begin_curve_with(sketch, 3, 3, 0, 0.5)
    for (let i = 0; i < 12; i++) add(at(i), at((i + 1) % 12))
    scene.sketch_end_curve(sketch)
    for (const [a, b] of L) add(a, b)
    scene.sketch_end_gesture(sketch)
    scene.transform_selection(new Uint8Array([2]), new BigUint64Array([inst]), new BigUint64Array(0), STRETCH_X)
    invalidatePlaneUnits()
    const ctx = ctxOfPlane([0, 0, 0], [0, 0, 1], inst) as string
    const circle = readPlaneUnits(ws(scene), ctx)!.units.find((u) => u.edges.length === 12)!
    const line = edge(scene, ctx, [2, 0, 0], [2, 1, 0])
    commitSelectionTransform(ws(scene), [draftRef('draft-island', ctx, circle.key), line], shift(0, 0, 1), inst)
    const geoms = [...scene.component_member_sketches(comp)].flatMap((sk) =>
      [...scene.sketch_island_ids(sk)]
        .flatMap((i) => [...scene.sketch_island_edges(sk, i)])
        .flatMap((e) => {
          const curve = scene.sketch_edge_curve(sk, e)
          const g = curve === undefined ? undefined : scene.sketch_curve_geom(sk, curve)
          return g === undefined ? [] : [[...g].map((x) => Math.round(x * 1e6) / 1e6 + 0).join(',')]
        }),
    )
    expect(geoms).toEqual(Array(12).fill('3,3,1,0.5'))
  })

  it('keep a circle a true curve in a copy', () => {
    const { scene, inst, comp } = boxComponent()
    const sketch = scene.begin_sketch_on_plane_in_instance(inst, 0, 0, 0, 0, 0, 1)
    const at = (i: number): P => [3 + 0.5 * Math.cos((i * Math.PI) / 6), 3 + 0.5 * Math.sin((i * Math.PI) / 6), 0]
    scene.sketch_begin_gesture(sketch)
    scene.sketch_begin_curve_with(sketch, 3, 3, 0, 0.5)
    for (let i = 0; i < 12; i++) {
      const [a, b] = [at(i), at((i + 1) % 12)]
      scene.sketch_add_segment(sketch, a[0], a[1], a[2], b[0], b[1], b[2]).free()
    }
    scene.sketch_end_curve(sketch)
    scene.sketch_end_gesture(sketch)
    scene.transform_selection(new Uint8Array([2]), new BigUint64Array([inst]), new BigUint64Array(0), STRETCH_X)
    invalidatePlaneUnits()
    const ctx = ctxOfPlane([0, 0, 0], [0, 0, 1], inst) as string
    const [circle] = readPlaneUnits(ws(scene), ctx)!.units
    duplicateSketchSelectionByAffineArray(ws(scene), [draftRef('draft-island', ctx, circle.key)], [shift(0, 0, 1)])
    const geoms = [...scene.component_member_sketches(comp)].flatMap((sk) =>
      [...scene.sketch_island_ids(sk)]
        .flatMap((i) => [...scene.sketch_island_edges(sk, i)])
        .flatMap((e) => {
          const curve = scene.sketch_edge_curve(sk, e)
          const g = curve === undefined ? undefined : scene.sketch_curve_geom(sk, curve)
          return g === undefined ? [] : [[...g].map((x) => Math.round(x * 1e6) / 1e6 + 0).join(',')]
        }),
    )
    expect(geoms.sort()).toEqual([...Array(12).fill('3,3,0,0.5'), ...Array(12).fill('3,3,1,0.5')])
  })
})
