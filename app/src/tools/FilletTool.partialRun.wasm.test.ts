/**
 * One edge picked with propagation off where it is only part of a smooth run,
 * through the real compiled kernel (a Preview build): a part that can be
 * blended alone is picked alone, and one that cannot takes the whole run.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import type { LineSegments2 } from 'three/examples/jsm/lines/LineSegments2.js'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { FilletTool, type FilletHooks } from './FilletTool'
import { resolveHover } from './filletPick'
import { getFilletSettings, resetFilletSettingsForTest, setFilletProfile } from './filletSettings'
import type { Ray } from '../viewport/math'
import { setLengthUnit } from '../settings/units'

const __dirname = fileURLToPath(new URL('.', import.meta.url))
const corpus = (name: string): string => resolve(__dirname, `../../../corpus/curves/${name}.json`)

interface Step {
  method: string
  as: string
  params: unknown
}
const models = new Map<string, Step[]>()

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
  for (const name of ['slotted-box', 'square-boss']) {
    models.set(name, (JSON.parse(await readFile(corpus(name), 'utf8')) as { build: Step[] }).build)
  }
})

beforeEach(() => {
  resetFilletSettingsForTest()
  setLengthUnit('mm')
})

afterEach(() => {
  setLengthUnit('m')
})

type V3 = [number, number, number]

/** A ray from `eye` through `at`, both in millimeters. */
function through(eye: V3, at: V3): Ray {
  const d: V3 = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]]
  const l = Math.hypot(...d)
  return { origin: [eye[0] / 1000, eye[1] / 1000, eye[2] / 1000], direction: [d[0] / l, d[1] / l, d[2] / l] }
}

// A 120 x 80 x 30 mm box with a stadium slot cut 12 mm into its top: each
// rim of the slot is one smooth run of two straight sides and two half
// circles.
const TOP_STRAIGHT = through([60, 31.8, 60], [60, 31.8, 30])
const TOP_ARC = through([90.2, 40.5, 60], [90.2, 40.5, 30])
const FLOOR_STRAIGHT = through([60, 45, 50], [60, 32.2, 18])
const FLOOR_ARC = through([78, 40.5, 50], [89.8, 40.5, 18])

function setup(model = 'slotted-box') {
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
    // A command that writes answers per command.
    return reply.result.results?.[0] ?? reply.result
  }
  call(1, 'hew.meta.hello', { protocol: 1 })
  call(2, 'hew.doc.attach', {})
  models.get(model)!.forEach((s, i) => refs.set(s.as, call(i + 3, s.method, filled(s.params))))
  const ids = Array.from(scene.object_ids())
  expect(ids).toHaveLength(1)
  const group = new THREE.Group()
  const hooks = {
    onCommit: vi.fn(),
    onSketchChange: vi.fn(),
    onToast: vi.fn(),
    onMeasurement: vi.fn(),
    requestRender: vi.fn(),
    setFaceMask: vi.fn(() => true),
    clearFaceMask: vi.fn(),
  }
  const tool = new FilletTool(scene, group, hooks as unknown as FilletHooks, { schedule: (cb) => cb() })
  return { scene, tool, group, hooks, box: ids[0] }
}

type Harness = ReturnType<typeof setup>

/** The edge under `ray` and its smooth run. */
function edgesAt(h: Harness, ray: Ray): { part: bigint[]; run: bigint[] } {
  const read = (noPropagate: boolean): bigint[] => {
    const hover = resolveHover(h.scene, ray, { noPropagate, worldPerPixel: null })
    if (hover.kind !== 'edge') throw new Error(`no edge: ${hover.kind}`)
    return hover.chain.edges
  }
  return { part: read(true), run: read(false) }
}

function segments(h: Harness): number {
  const line = h.group.getObjectByName('FilletHighlight') as LineSegments2 | undefined
  return line === undefined ? 0 : line.geometry.getAttribute('instanceStart').count
}

function hover(h: Harness, ray: Ray): void {
  h.tool.onPointerScreenMove(100, 100)
  h.tool.onPointerMove(null, ray)
}

function click(h: Harness, ray: Ray, shift = false): void {
  h.tool.setShiftHeld(shift)
  hover(h, ray)
  h.tool.onPointerDown(null, ray)
  h.tool.onPointerUp(null, ray)
  h.tool.setShiftHeld(false)
}

function type(h: Harness, text: string): void {
  for (const k of text) h.tool.onKey({ key: k } as KeyboardEvent)
}

const enter = (h: Harness): void => h.tool.onKey({ key: 'Enter' } as KeyboardEvent)

function tapAlt(h: Harness): void {
  h.tool.setAltHeld(true)
  h.tool.setAltHeld(false)
}

const toasts = (h: Harness): string[] => h.hooks.onToast.mock.calls.map((c) => String(c[0]))

/** The edges of the last committed blend. */
function committed(h: Harness, spy: { mock: { calls: unknown[][] } }): string[] {
  const last = spy.mock.calls[spy.mock.calls.length - 1]
  return (JSON.parse(last[1] as string) as { edges: string[] }).edges.sort()
}

const sorted = (e: bigint[]): string[] => e.map(String).sort()

const PARTS = [
  ['a half circle of the slot rim', 'round', TOP_ARC],
  ['a half circle of the slot rim', 'chamfer', TOP_ARC],
  ['a straight side of the slot floor', 'round', FLOOR_STRAIGHT],
  ['a straight side of the slot floor', 'chamfer', FLOOR_STRAIGHT],
  ['a half circle of the slot floor', 'round', FLOOR_ARC],
  ['a half circle of the slot floor', 'chamfer', FLOOR_ARC],
] as const

describe('a part of a smooth run that cannot be blended alone, propagation off', () => {
  it.each(PARTS)('takes the whole run: %s, %s', (_, kind, ray) => {
    const h = setup()
    setFilletProfile({ kind })
    const { part, run } = edgesAt(h, ray)
    expect(part.length).toBeLessThan(run.length)
    h.tool.setCtrlHeld(true)
    hover(h, ray)
    expect(segments(h)).toBe(run.length)
    click(h, ray)
    expect(segments(h)).toBe(run.length)
    type(h, '0.5')
    expect(segments(h)).toBe(run.length)
    const spy = vi.spyOn(h.scene, 'blend_edges')
    enter(h)
    expect(toasts(h)).toEqual([])
    expect(committed(h, spy)).toEqual(sorted(run))
    expect(h.scene.object_solid(h.box)).toBe(true)
  })

  it('collects as the whole run, drops it clicked again, and makes it', () => {
    const h = setup()
    const { run } = edgesAt(h, TOP_ARC)
    h.tool.setCtrlHeld(true)
    click(h, TOP_ARC, true)
    expect(h.tool.statusHint()).toMatch(new RegExp(`^${run.length} edges picked`))
    hover(h, through([500, 500, 100], [500, 500, 99]))
    expect(segments(h)).toBe(run.length)
    // Any lit edge of it clicked again drops it.
    click(h, TOP_STRAIGHT, true)
    expect(h.tool.statusHint()).not.toMatch(/picked/)
    click(h, TOP_ARC, true)
    const spy = vi.spyOn(h.scene, 'blend_edges')
    type(h, '0.5')
    enter(h)
    expect(toasts(h)).toEqual([])
    expect(committed(h, spy)).toEqual(sorted(run))
  })

  it('names the same limit as with propagation on, and builds at it', () => {
    const made = (noPropagate: boolean): { shown: string; status: string } => {
      const h = setup()
      h.tool.setCtrlHeld(noPropagate)
      click(h, TOP_ARC)
      type(h, '20')
      const shown = h.tool.statusHint()
      enter(h)
      expect(toasts(h)).toEqual([])
      return { shown, status: h.tool.statusHint() }
    }
    const part = made(true)
    expect(part.shown).toMatch(/^Radius limited to /)
    expect(part.status).toMatch(/^Fits up to /)
    expect(part).toEqual(made(false))
  })
})

describe('a part of a smooth run that can be blended alone, propagation off', () => {
  it.each(['round', 'chamfer'] as const)('stays the part: a straight side of the slot rim, %s', (kind) => {
    const h = setup()
    setFilletProfile({ kind })
    const { part, run } = edgesAt(h, TOP_STRAIGHT)
    expect(part.length).toBeLessThan(run.length)
    h.tool.setCtrlHeld(true)
    hover(h, TOP_STRAIGHT)
    expect(segments(h)).toBe(part.length)
    click(h, TOP_STRAIGHT)
    type(h, '0.5')
    expect(segments(h)).toBe(part.length)
    const spy = vi.spyOn(h.scene, 'blend_edges')
    enter(h)
    expect(toasts(h)).toEqual([])
    expect(committed(h, spy)).toEqual(sorted(part))
  })
})

describe('the whole run as the profile changes', () => {
  it('stays lit through an Alt swap, hovering and armed', () => {
    const h = setup()
    const { run } = edgesAt(h, FLOOR_STRAIGHT)
    h.tool.setCtrlHeld(true)
    hover(h, FLOOR_STRAIGHT)
    expect(segments(h)).toBe(run.length)
    tapAlt(h)
    expect(getFilletSettings().profile.kind).toBe('chamfer')
    expect(segments(h)).toBe(run.length)
    click(h, FLOOR_STRAIGHT)
    type(h, '0.5')
    tapAlt(h)
    expect(segments(h)).toBe(run.length)
    const spy = vi.spyOn(h.scene, 'blend_edges')
    enter(h)
    expect(toasts(h)).toEqual([])
    expect(committed(h, spy)).toEqual(sorted(run))
  })
})

describe('other places a part of a run is picked, propagation off', () => {
  it('takes the whole run on a boss base edge beside a rounded upright', () => {
    const h = setup('square-boss')
    // The upright edge at the front right corner of the boss.
    click(h, through([40, -40, 6.5], [10, -9.9, 6.5]))
    type(h, '0.5')
    enter(h)
    expect(toasts(h)).toEqual([])
    const base = through([0, -30, 30], [0, -10.1, 4])
    const { part, run } = edgesAt(h, base)
    expect(part.length).toBeLessThan(run.length)
    h.tool.setCtrlHeld(true)
    hover(h, base)
    const lit = segments(h)
    expect(lit).toBeGreaterThan(part.length)
    click(h, base)
    type(h, '0.5')
    expect(segments(h)).toBe(lit)
    const spy = vi.spyOn(h.scene, 'blend_edges')
    enter(h)
    expect(toasts(h)).toEqual([])
    expect(committed(h, spy)).toHaveLength(lit)
    expect(h.scene.object_solid(h.box)).toBe(true)
  })

  it('takes the whole run inside a component', () => {
    const h = setup()
    h.scene.make_component(new Uint8Array([0]), new BigUint64Array([h.box]))
    const { run } = edgesAt(h, TOP_ARC)
    h.tool.setCtrlHeld(true)
    hover(h, TOP_ARC)
    expect(segments(h)).toBe(run.length)
    click(h, TOP_ARC)
    type(h, '0.5')
    const spy = vi.spyOn(h.scene, 'blend_edges_in_component')
    enter(h)
    expect(toasts(h)).toEqual([])
    expect(spy).toHaveBeenCalledTimes(1)
  })

  it('asks whether a part builds once, not on every pointer move', () => {
    const h = setup()
    const spy = vi.spyOn(h.scene, 'blend_preview')
    h.tool.setCtrlHeld(true)
    hover(h, TOP_ARC)
    const asked = spy.mock.calls.length
    for (let i = 0; i < 5; i++) hover(h, TOP_ARC)
    expect(spy.mock.calls.length).toBe(asked)
  })
})
