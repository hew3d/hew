/**
 * What the Fillet tool tells the kernel was picked, through the real compiled
 * kernel: every spec it sends carries `pick`, the edges picked with following
 * on (`follow`) and those picked exactly, with Ctrl/Cmd (`exact`). The
 * preview, the size searches and the commit send the same one.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { FilletTool, type FilletHooks } from './FilletTool'
import { resolveHover } from './filletPick'
import { ChainPlans } from './fillet/chains'
import type { Pick } from './fillet/types'
import { resetFilletSettingsForTest, setFilletProfile } from './filletSettings'
import type { Ray } from '../viewport/math'
import { setLengthUnit } from '../settings/units'

const __dirname = fileURLToPath(new URL('.', import.meta.url))
let slottedBox: Array<{ method: string; as: string; params: unknown }>

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
  const file = resolve(__dirname, '../../../corpus/curves/slotted-box.json')
  slottedBox = (JSON.parse(await readFile(file, 'utf8')) as { build: typeof slottedBox }).build
})

beforeEach(() => {
  resetFilletSettingsForTest()
  setLengthUnit('mm')
})

afterEach(() => {
  setLengthUnit('m')
})

type V3 = [number, number, number]

/** A ray from straight above (x, y) looking down. */
const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })

/** A ray from `eye` through `at`, both in millimeters. */
function through(eye: V3, at: V3): Ray {
  const d: V3 = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]]
  const l = Math.hypot(...d)
  return { origin: [eye[0] / 1000, eye[1] / 1000, eye[2] / 1000], direction: [d[0] / l, d[1] / l, d[2] / l] }
}

// The 100 x 60 x 40 mm box, its corner at the origin.
const BACK_TOP = down(0.05, 0.0598)
const FRONT_TOP = down(0.05, 0.0002)
const LEFT_TOP = down(0.0002, 0.03)
/** The middle of the top face, from close enough that no edge is within the
 *  pointer's reach. */
const TOP_FACE: Ray = { origin: [0.05, 0.03, 0.5], direction: [0, 0, -1] }
/** A half circle of the slot rim in the slotted box. */
const SLOT_ARC = through([90.2, 40.5, 60], [90.2, 40.5, 30])

function toolOn(scene: Scene) {
  const hooks = {
    onCommit: vi.fn(),
    onSketchChange: vi.fn(),
    onToast: vi.fn(),
    onMeasurement: vi.fn(),
    requestRender: vi.fn(),
    setFaceMask: vi.fn(() => true),
    clearFaceMask: vi.fn(),
  }
  const tool = new FilletTool(scene, new THREE.Group(), hooks as unknown as FilletHooks, { schedule: (cb) => cb() })
  const spies = {
    preview: vi.spyOn(scene, 'blend_preview'),
    typed: vi.spyOn(scene, 'blend_preview_typed'),
    commit: vi.spyOn(scene, 'blend_edges'),
    candidates: vi.spyOn(scene, 'pick_candidates'),
    limit: vi.spyOn(scene, 'max_blend_size'),
  }
  return { scene, tool, hooks, spies }
}

type Harness = ReturnType<typeof toolOn>

/** The closed outline `points` on the ground, extruded `h`. */
function prism(scene: Scene, points: Array<[number, number]>, h: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  for (let i = 0; i < points.length; i++) {
    const a = points[i]
    const b = points[(i + 1) % points.length]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, Array.from(scene.sketch_regions(sketch))[0], h)
}

const BOX: Array<[number, number]> = [
  [0, 0],
  [0.1, 0],
  [0.1, 0.06],
  [0, 0.06],
]

function boxHarness() {
  const scene = new Scene()
  const box = prism(scene, BOX, 0.04)
  return { ...toolOn(scene), box }
}

function slotHarness() {
  const scene = new Scene()
  const conn = scene.api_connection_open()
  const refs = new Map<string, Record<string, unknown>>()
  const filled = (v: unknown): unknown => {
    if (Array.isArray(v)) return v.map(filled)
    if (typeof v === 'string' && v.endsWith('mm')) return Number(v.slice(0, -2)) / 1000
    if (typeof v !== 'object' || v === null) return v
    const ref = (v as { $ref?: string }).$ref
    if (ref !== undefined) {
      const [name, field] = ref.split('#/')
      return refs.get(name)?.[field]
    }
    return Object.fromEntries(Object.entries(v).map(([k, x]) => [k, filled(x)]))
  }
  const call = (id: number, method: string, params: unknown): Record<string, unknown> => {
    const out = JSON.parse(scene.api_dispatch(conn, JSON.stringify({ jsonrpc: '2.0', id, method, params })) ?? '{}') as { reply: string }
    const reply = JSON.parse(out.reply)
    if (reply.error !== undefined) throw new Error(`${method}: ${JSON.stringify(reply.error)}`)
    return reply.result.results?.[0] ?? reply.result
  }
  call(1, 'hew.meta.hello', { protocol: 1 })
  call(2, 'hew.doc.attach', {})
  slottedBox.forEach((s, i) => refs.set(s.as, call(i + 3, s.method, filled(s.params))))
  return toolOn(scene)
}

function hover(h: Harness, ray: Ray): void {
  h.tool.onPointerScreenMove(100, 100)
  h.tool.onPointerMove(null, ray)
}

function click(h: Harness, ray: Ray, mods: { shift?: boolean; ctrl?: boolean } = {}): void {
  h.tool.setShiftHeld(mods.shift === true)
  h.tool.setCtrlHeld(mods.ctrl === true)
  hover(h, ray)
  h.tool.onPointerDown(null, ray)
  h.tool.onPointerUp(null, ray)
  h.tool.setShiftHeld(false)
  h.tool.setCtrlHeld(false)
}

function type(h: Harness, text: string): void {
  for (const k of text) h.tool.onKey({ key: k } as KeyboardEvent)
}

const enter = (h: Harness): void => h.tool.onKey({ key: 'Enter' } as KeyboardEvent)

/** The edge under `ray`, as a click with or without Ctrl takes it. */
function edgeAt(h: Harness, ray: Ray, ctrl = false): string {
  const got = resolveHover(h.scene, ray, { noPropagate: ctrl, worldPerPixel: null })
  if (got.kind !== 'edge') throw new Error(`no edge: ${got.kind}`)
  return String(got.edge)
}

interface Sent {
  edges: string[]
  pick?: { follow?: string[]; exact?: string[] }
}

/** The pick of one spec, its lists in a fixed order. */
function pickIn(json: unknown): { follow: string[]; exact: string[] } | undefined {
  const { pick } = JSON.parse(json as string) as Sent
  if (pick === undefined) return undefined
  return { follow: [...(pick.follow ?? [])].sort(), exact: [...(pick.exact ?? [])].sort() }
}

/** Every pick sent in previews: `blend_preview` and `blend_preview_typed`. */
function previewed(h: Harness): unknown[] {
  return [...h.spies.preview.mock.calls, ...h.spies.typed.mock.calls].map((c) => pickIn(c[1]))
}

/** Sizes the armed or collected picks by typing and commits them; returns the
 *  pick the commit carried, after checking every preview and probe carried
 *  the same. Collected picks commit with no preview (`previews` false). */
function commitPick(h: Harness, previews = true): { follow: string[]; exact: string[] } | undefined {
  type(h, '1')
  enter(h)
  expect(h.hooks.onToast).not.toHaveBeenCalled()
  expect(h.spies.commit).toHaveBeenCalledTimes(1)
  const got = pickIn(h.spies.commit.mock.calls[0][1])
  const seen = previewed(h)
  if (previews) expect(seen.length).toBeGreaterThan(0)
  for (const p of seen) expect(p).toEqual(got)
  for (const c of h.spies.candidates.mock.calls) expect(pickIn(c[4])).toEqual(got)
  for (const c of h.spies.limit.mock.calls) expect(pickIn(c[1])).toEqual(got)
  return got
}

const sorted = (e: string[]): string[] => [...e].sort()

describe('the pick the Fillet tool sends', () => {
  it('sends a clicked edge as followed', () => {
    const h = boxHarness()
    const edge = edgeAt(h, BACK_TOP)
    click(h, BACK_TOP)
    expect(commitPick(h)).toEqual({ follow: [edge], exact: [] })
    // The size limits were searched with it too.
    expect(h.spies.candidates).toHaveBeenCalled()
  })

  it.each(['Ctrl', 'Cmd'])('sends a %s-clicked edge as exact', () => {
    const h = boxHarness()
    const edge = edgeAt(h, BACK_TOP, true)
    // The Viewport pushes either key as the one held state.
    click(h, BACK_TOP, { ctrl: true })
    expect(commitPick(h)).toEqual({ follow: [], exact: [edge] })
  })

  it('leaves an empty list out of the spec', () => {
    const h = boxHarness()
    click(h, BACK_TOP)
    commitPick(h)
    expect(Object.keys((JSON.parse(h.spies.commit.mock.calls[0][1]) as Sent).pick ?? {})).toEqual(['follow'])
  })

  it('sends a Ctrl pick widened to its whole run as followed from the edge clicked', () => {
    const h = slotHarness()
    setFilletProfile({ kind: 'round' })
    const part = resolveHover(h.scene, SLOT_ARC, { noPropagate: true, worldPerPixel: null })
    if (part.kind !== 'edge') throw new Error(`no edge: ${part.kind}`)
    const edge = String(part.edge)
    click(h, SLOT_ARC, { ctrl: true })
    // Whether the part alone builds was asked with it as exact.
    expect(previewed(h)).toContainEqual({ follow: [], exact: sorted(part.chain.edges.map(String)) })
    type(h, '0.5')
    h.spies.preview.mockClear()
    h.spies.typed.mockClear()
    enter(h)
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    expect(pickIn(h.spies.commit.mock.calls[0][1])).toEqual({ follow: [edge], exact: [] })
    expect((JSON.parse(h.spies.commit.mock.calls[0][1]) as Sent).edges.length).toBeGreaterThan(1)
  })

  it('sends a clicked face as followed from its edges', () => {
    const h = boxHarness()
    const edges = [BACK_TOP, FRONT_TOP, LEFT_TOP, down(0.0998, 0.03)].map((r) => edgeAt(h, r))
    // Ctrl does not make a face pick exact.
    click(h, TOP_FACE, { ctrl: true })
    expect(commitPick(h)).toEqual({ follow: sorted(edges), exact: [] })
  })

  it('follows every edge of a face loop the clicked facet does not border', () => {
    // A half cylinder: its curved wall is one face made of facets, and the
    // loop round it has two uprights that the middle facet does not touch.
    const scene = new Scene()
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    const n = 16
    const at = (i: number): [number, number] => [0.05 * Math.cos((Math.PI * i) / n), 0.05 * Math.sin((Math.PI * i) / n)]
    scene.sketch_begin_curve_with(sketch, 0, 0, 0, 0.05)
    for (let i = 0; i < n; i++) scene.sketch_add_segment(sketch, ...at(i), 0, ...at(i + 1), 0)
    scene.sketch_end_curve(sketch)
    scene.sketch_add_segment(sketch, ...at(n), 0, ...at(0), 0)
    scene.extrude_region(sketch, Array.from(scene.sketch_regions(sketch))[0], 0.04)
    const h = toolOn(scene)
    const wall: Ray = { origin: [0.004, 0.2, 0.02], direction: [0, -1, 0] }
    const got = resolveHover(scene, wall, { noPropagate: false, worldPerPixel: null })
    if (got.kind !== 'face') throw new Error(`no face: ${got.kind}`)
    const loop = got.chain.edges.map(String)
    const onFacet = got.chain.edges.filter((e) => Array.from(scene.edge_faces(got.object, e)).includes(got.face))
    expect(onFacet.length).toBeLessThan(loop.length)
    click(h, wall)
    expect(commitPick(h)).toEqual({ follow: sorted(loop), exact: [] })
  })

  it('sends select-all as every sharp edge followed', () => {
    const h = boxHarness()
    const edges = Array.from(h.scene.object_sharp_edges(h.box), String)
    expect(edges).toHaveLength(12)
    hover(h, TOP_FACE)
    expect(h.tool.armHoveredObject()).toBe(true)
    expect(commitPick(h)).toEqual({ follow: sorted(edges), exact: [] })
  })

  it('sends a Shift-collected mix as both lists', () => {
    const h = boxHarness()
    const exact = edgeAt(h, BACK_TOP, true)
    const follow = edgeAt(h, FRONT_TOP)
    click(h, BACK_TOP, { shift: true, ctrl: true })
    click(h, FRONT_TOP, { shift: true })
    expect(commitPick(h, false)).toEqual({ follow: [follow], exact: [exact] })
  })

  it('keeps the pick where the size takes a shorter chain than the one clicked', () => {
    const h = boxHarness()
    const front = resolveHover(h.scene, FRONT_TOP, { noPropagate: false, worldPerPixel: null })
    if (front.kind !== 'edge') throw new Error(`the front edge: ${front.kind}`)
    h.scene.blend_edges(
      h.box,
      JSON.stringify({
        edges: front.chain.edges.map(String),
        profile: { kind: 'round', radius: 0.0005, segments: 6 },
        corners: 'default',
      }),
    )
    h.spies.commit.mockClear()
    const edge = edgeAt(h, LEFT_TOP)
    click(h, LEFT_TOP)
    expect(commitPick(h)).toEqual({ follow: [edge], exact: [] })
    expect((JSON.parse(h.spies.commit.mock.calls[0][1]) as Sent).edges).toEqual([edge])
  })

  it('does not answer for an exact pick with what a followed one was told', () => {
    const h = slotHarness()
    const got = resolveHover(h.scene, SLOT_ARC, { noPropagate: true, worldPerPixel: null })
    if (got.kind !== 'edge') throw new Error(`no edge: ${got.kind}`)
    const run = resolveHover(h.scene, SLOT_ARC, { noPropagate: false, worldPerPixel: null })
    if (run.kind !== 'edge') throw new Error(`no run: ${run.kind}`)
    const part: Pick = {
      object: got.object,
      frame: got.frame,
      chain: got.chain,
      seeds: [],
      exact: true,
      face: false,
      run: { edge: got.edge, chain: run.chain },
      hitFace: got.hitFace,
      point: got.point,
    }
    const plans = new ChainPlans(h.scene, () => '')
    plans.widenPicks([part], { kind: 'round' })
    expect(plans.knownWidening(part, { kind: 'round' })).not.toBeNull()
    expect(plans.knownWidening({ ...part, exact: false }, { kind: 'round' })).toBeNull()
  })
})
