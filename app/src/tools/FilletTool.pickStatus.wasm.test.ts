/**
 * Fillet picking and status through the real compiled kernel (a Preview
 * build): dropping a widened pick, hovering with propagation off on a large
 * solid, a hover that outlives its object, a profile change under collected
 * picks, and one size over two objects with different limits.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import type { LineSegments2 } from 'three/examples/jsm/lines/LineSegments2.js'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { FilletTool, type FilletHooks, type FilletOptions } from './FilletTool'
import { resolveHover } from './filletPick'
import { limitedSentence } from './filletMath'
import { SyncBlendPreviewer, type BlendPreviewer } from './fillet/previewer'
import { resetFilletSettingsForTest, setFilletProfile } from './filletSettings'
import type { Ray } from '../viewport/math'
import { formatLengthLimit, setLengthUnit } from '../settings/units'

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

const TOP_ARC = through([90.2, 40.5, 60], [90.2, 40.5, 30])
const FLOOR_STRAIGHT = through([60, 45, 50], [60, 32.2, 18])
const NOWHERE = through([500, 500, 100], [500, 500, 99])

function setup(model: string | null, opts: FilletOptions = {}) {
  const scene = new Scene()
  if (model !== null) build(scene, model)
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
  const tool = new FilletTool(scene, group, hooks as unknown as FilletHooks, { schedule: (cb) => cb(), ...opts })
  return { scene, tool, group, hooks }
}

function build(scene: Scene, model: string): void {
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
  models.get(model)!.forEach((s, i) => refs.set(s.as, call(i + 3, s.method, filled(s.params))))
}

type Harness = ReturnType<typeof setup>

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

describe('a widened pick clicked again where it is lit', () => {
  it('is dropped, also past the end of an earlier round', () => {
    const h = setup('square-boss')
    click(h, through([40, -40, 6.5], [10, -9.9, 6.5]))
    type(h, '0.5')
    enter(h)
    const front = through([0, -30, 30], [0, -10.1, 4])
    const right = through([30, 0, 30], [10.1, 0, 4])
    h.tool.setCtrlHeld(true)
    const other = edgesAt(h, right).part
    click(h, front, true)
    hover(h, NOWHERE)
    const lit = segments(h)
    expect(lit).toBeGreaterThan(1)
    expect(h.tool.statusHint()).toMatch(new RegExp(`^${lit} edges picked`))
    expect(other.length).toBeGreaterThan(0)
    click(h, right, true)
    expect(h.tool.statusHint()).not.toMatch(/picked/)
    hover(h, NOWHERE)
    expect(segments(h)).toBe(0)
  })
})

describe('hovering with propagation off on a solid too large to ask at once', () => {
  function deferred() {
    const waiting = new Set<() => void>()
    const opts: FilletOptions = {
      inlineProbeEdges: 0,
      defer: (cb) => {
        waiting.add(cb)
        return () => void waiting.delete(cb)
      },
    }
    const rest = (): void => {
      for (const cb of [...waiting]) {
        waiting.delete(cb)
        cb()
      }
    }
    return { opts, rest, waiting }
  }

  it('asks the kernel nothing until the pointer rests, then lights what a click takes', () => {
    const d = deferred()
    const h = setup('slotted-box', d.opts)
    const { part, run } = edgesAt(h, TOP_ARC)
    const quick = vi.spyOn(h.scene, 'blend_preview')
    const typed = vi.spyOn(h.scene, 'blend_preview_typed')
    h.tool.setCtrlHeld(true)
    for (let i = 0; i < 3; i++) hover(h, TOP_ARC)
    expect(quick.mock.calls.length + typed.mock.calls.length).toBe(0)
    expect(segments(h)).toBe(part.length)
    expect(d.waiting.size).toBe(1)
    h.hooks.requestRender.mockClear()
    d.rest()
    expect(segments(h)).toBe(run.length)
    expect(h.hooks.requestRender).toHaveBeenCalled()
    // Known now: lit at once, with nothing waiting.
    hover(h, TOP_ARC)
    expect(segments(h)).toBe(run.length)
    expect(d.waiting.size).toBe(0)
  })

  it('takes the same edges when clicked before the pointer rests', () => {
    const d = deferred()
    const h = setup('slotted-box', d.opts)
    const { run } = edgesAt(h, TOP_ARC)
    h.tool.setCtrlHeld(true)
    click(h, TOP_ARC)
    type(h, '0.5')
    const spy = vi.spyOn(h.scene, 'blend_edges')
    enter(h)
    expect((JSON.parse(spy.mock.calls[0][1]) as { edges: string[] }).edges).toHaveLength(run.length)
  })

  it('drops what is waiting when the pointer leaves or the tool is put away', () => {
    const d = deferred()
    const h = setup('slotted-box', d.opts)
    h.tool.setCtrlHeld(true)
    hover(h, TOP_ARC)
    hover(h, NOWHERE)
    expect(d.waiting.size).toBe(0)
    hover(h, TOP_ARC)
    h.tool.cancel()
    expect(d.waiting.size).toBe(0)
  })
})

describe('a hover that outlives its object', () => {
  function undoneUnderTheHover(): Harness {
    const h = setup('slotted-box')
    h.tool.setCtrlHeld(true)
    hover(h, TOP_ARC)
    while (h.scene.object_ids().length > 0) h.scene.scene_undo().free()
    return h
  }

  it('is let go at a document reset', () => {
    const h = undoneUnderTheHover()
    expect(() => h.tool.onDocumentReset()).not.toThrow()
  })

  it('is let go at an Alt tap', () => {
    const h = undoneUnderTheHover()
    h.tool.onHistoryChanged()
    expect(() => {
      h.tool.setAltHeld(true)
      h.tool.setAltHeld(false)
    }).not.toThrow()
    expect(segments(h)).toBe(0)
  })
})

describe('the profile changed under collected picks', () => {
  it('relights them as the new profile takes them, with no pointer move', () => {
    const h = setup('slotted-box')
    setFilletProfile({ kind: 'bullnose' })
    const { part, run } = edgesAt(h, FLOOR_STRAIGHT)
    h.tool.setCtrlHeld(true)
    click(h, FLOOR_STRAIGHT, true)
    hover(h, NOWHERE)
    expect(segments(h)).toBe(part.length)
    h.hooks.requestRender.mockClear()
    setFilletProfile({ kind: 'round' })
    expect(segments(h)).toBe(run.length)
    expect(h.hooks.requestRender).toHaveBeenCalled()
    setFilletProfile({ kind: 'bullnose' })
    expect(segments(h)).toBe(part.length)
    h.tool.cancel()
    h.hooks.requestRender.mockClear()
    setFilletProfile({ kind: 'round' })
    expect(h.hooks.requestRender).not.toHaveBeenCalled()
  })
})

describe('one size over two objects with different limits', () => {
  function box(scene: Scene, x0: number, d: number): bigint {
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    const c: Array<[number, number]> = [[x0, 0], [x0 + 1, 0], [x0 + 1, d], [x0, d]]
    for (let i = 0; i < 4; i++) {
      const [a, b] = [c[i], c[(i + 1) % 4]]
      scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
    }
    return scene.extrude_region(sketch, Array.from(scene.sketch_regions(sketch))[0], 0.5)
  }
  const down = (x: number): Ray => ({ origin: [x, 0.004, 10], direction: [0, 0, -1] })
  const radiusOf = (spec: string): number => (JSON.parse(spec) as { profile: { radius: number } }).profile.radius

  it.each([
    ['the tighter picked last', 0.5, 2.5],
    ['the tighter picked first', 2.5, 0.5],
  ])('names the tighter limit and previews what it makes: %s', (_, first, second) => {
    const h = setup(null)
    const big = box(h.scene, 0, 1)
    const thin = box(h.scene, 2, 0.2)
    const typed = vi.spyOn(h.scene, 'blend_preview_typed')
    click(h, down(first), true)
    click(h, down(second))
    type(h, '700')
    expect(h.tool.statusHint()).toMatch(/^Radius limited to 199\.9 mm/)
    const previewed = (o: bigint): number => radiusOf(typed.mock.calls.filter((c) => c[0] === o).at(-1)![1])
    const shown = [previewed(big), previewed(thin)]
    let patches = 0
    h.group.traverse((o) => {
      if (o.name === 'FilletPatch') patches++
    })
    expect(patches).toBe(2)
    const blend = vi.spyOn(h.scene, 'blend_edges')
    enter(h)
    expect(h.tool.statusHint()).toMatch(/199\.9 mm/)
    const made = (o: bigint): number => radiusOf(blend.mock.calls.filter((c) => c[0] === o).at(-1)![1])
    // The looser box was last previewed at the size both are made at.
    expect(made(big)).toBeCloseTo(0.2, 5)
    expect(made(thin)).toBeCloseTo(made(big), 9)
    expect(shown[0]).toBeCloseTo(made(big), 5)
  })

  it('holds a dragged size at the tighter limit on both', () => {
    const h = setup(null)
    const big = box(h.scene, 0, 1)
    box(h.scene, 2, 0.2)
    click(h, down(0.5), true)
    click(h, down(2.5))
    const quick = vi.spyOn(h.scene, 'blend_preview')
    const marker = h.tool.gizmoMarker({ kind: 'radius' })!
    const frame = h.tool.gizmoHandle()!
    const at = (size: number): Ray => ({ origin: [frame.base[0] + frame.axis[0] * size, frame.base[1] + frame.axis[1] * size, 10], direction: [0, 0, -1] })
    hover(h, { origin: [marker[0], marker[1], 10], direction: [0, 0, -1] })
    h.tool.onPointerDown(null, { origin: [marker[0], marker[1], 10], direction: [0, 0, -1] })
    for (const size of [0.7, 0.8]) {
      h.tool.onPointerScreenMove(300, 300)
      h.tool.onPointerMove(null, at(size))
      expect(h.tool.statusHint()).toMatch(/^Radius limited to 199\.9 mm/)
      expect(radiusOf(quick.mock.calls.filter((c) => c[0] === big).at(-1)![1])).toBeCloseTo(0.2, 5)
    }
  })

  it.each([
    ['300', 0.5, 2.5],
    ['300', 2.5, 0.5],
    ['700', 0.5, 2.5],
    ['700', 2.5, 0.5],
  ])('names the cause the tighter box gives alone: %s mm', (size, first, second) => {
    const alone = setup(null)
    box(alone.scene, 0, 1)
    box(alone.scene, 2, 0.2)
    click(alone, down(2.5))
    type(alone, size)
    const want = alone.tool.statusHint()
    expect(want).toMatch(/^Radius limited to 199\.9 mm/)
    const h = setup(null)
    box(h.scene, 0, 1)
    box(h.scene, 2, 0.2)
    click(h, down(first), true)
    click(h, down(second))
    type(h, size)
    expect(h.tool.statusHint()).toBe(want)
  })
})

describe('the cause named beside a looser object drawn again', () => {
  it('stays the tighter object\'s', () => {
    const scene = new Scene()
    const box = (x0: number, d: number): bigint => {
      const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
      const c: Array<[number, number]> = [[x0, 0], [x0 + 1, 0], [x0 + 1, d], [x0, d]]
      for (let i = 0; i < 4; i++) {
        const [a, b] = [c[i], c[(i + 1) % 4]]
        scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
      }
      return scene.extrude_region(sketch, Array.from(scene.sketch_regions(sketch))[0], 0.5)
    }
    box(0, 1)
    const thin = box(2, 0.2)
    const real = new SyncBlendPreviewer(scene, () => 0)
    // Only the thinner box's limits carry a cause of their own.
    const previewer: BlendPreviewer = {
      request: (req) => {
        const r = real.request(req)
        return r.kind === 'ok' && r.clamped && req.object === thin ? { ...r, limitedBy: 'face' } : r
      },
      cancel: () => {},
      dispose: () => {},
    }
    const group = new THREE.Group()
    const hooks = { onCommit: vi.fn(), onSketchChange: vi.fn(), onToast: vi.fn(), onMeasurement: vi.fn(), requestRender: vi.fn(), setFaceMask: vi.fn(() => true), clearFaceMask: vi.fn() }
    const tool = new FilletTool(scene, group, hooks as unknown as FilletHooks, { schedule: (cb) => cb(), previewer })
    const h = { scene, tool, group, hooks }
    const down = (x: number): Ray => ({ origin: [x, 0.004, 10], direction: [0, 0, -1] })
    for (const [first, second] of [[0.5, 2.5], [2.5, 0.5]]) {
      click(h, down(first), true)
      click(h, down(second))
      for (const k of ['3', '0', '0']) {
        tool.onKey({ key: k } as KeyboardEvent)
      }
      expect(tool.statusHint()).toBe(`Radius limited to 199.9 mm ${limitedSentence('Radius', 0.1999999, 'face', formatLengthLimit).split('199.9 mm ')[1]}`)
      tool.cancel()
    }
  })
})

describe('a key over a hover the document has moved on from, the pointer still', () => {
  const del = (h: Harness): void => h.tool.onKey({ key: 'Delete' } as KeyboardEvent)
  const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })

  function box(scene: Scene, z: number, h: number): bigint {
    const sketch = scene.begin_sketch_on_plane(0, 0, z, 0, 0, 1)
    const c: Array<[number, number]> = [[0, 0], [1, 0], [1, 1], [0, 1]]
    for (let i = 0; i < 4; i++) {
      const [a, b] = [c[i], c[(i + 1) % 4]]
      scene.sketch_add_segment(sketch, a[0], a[1], z, b[0], b[1], z)
    }
    return scene.extrude_region(sketch, Array.from(scene.sketch_regions(sketch))[0], h)
  }

  it('Delete leaves a blend that is not under the pointer', () => {
    const h = setup(null)
    box(h.scene, 0, 0.5)
    const front = down(0.5, 0.02)
    const back = down(0.5, 0.98)
    click(h, front)
    type(h, '100')
    enter(h)
    hover(h, front)
    expect(h.tool.statusHint()).toMatch(/resize this fillet/)
    // The round is undone and another edge rounded, the pointer not moving.
    h.scene.scene_undo().free()
    h.tool.onHistoryChanged()
    const other = setup(null)
    box(other.scene, 0, 0.5)
    const spy = vi.spyOn(other.scene, 'blend_edges')
    click(other, back)
    type(other, '100')
    enter(other)
    h.scene.blend_edges(spy.mock.calls[0][0], spy.mock.calls[0][1]).free()
    const depth = h.scene.undo_depth()
    expect(h.tool.capturesKey('Delete')).toBe(false)
    del(h)
    expect(h.scene.undo_depth()).toBe(depth)
  })

  it('arming the hovered object takes the one under the pointer now', () => {
    const h = setup(null)
    box(h.scene, 0, 0.5)
    box(h.scene, 1, 0.5)
    hover(h, down(0.5, 0.5))
    h.scene.scene_undo().free()
    h.tool.onHistoryChanged()
    expect(h.scene.object_ids()).toHaveLength(1)
    expect(h.tool.armHoveredObject()).toBe(true)
  })
})
