/**
 * The shorter chains beside an earlier round, through the real compiled
 * kernel (a Preview build), where a pick is more than one click on one edge
 * of one object: collected picks, a face pick, grips, a component instance,
 * a retype, and how often the kernel is asked.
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
import { resetFilletSettingsForTest } from './filletSettings'
import type { Ray } from '../viewport/math'
import { setLengthUnit } from '../settings/units'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

beforeEach(() => {
  resetFilletSettingsForTest()
  setLengthUnit('mm')
})

afterEach(() => {
  setLengthUnit('m')
})

/** The edge, the six chords of the earlier round's end and the upright. */
const WHOLE = 8
/** The clicked edge alone. */
const ALONE = 1

const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })
const key = (k: string): KeyboardEvent => ({ key: k }) as KeyboardEvent

/** On the top face just inside the edge at x = 0, which runs along y. */
const NEIGHBOR = down(0.0002, 0.03)
/** On the face at x = 0 just inside the upright edge at y = 0. */
const UPRIGHT: Ray = { origin: [-10, 0.0002, 0.02], direction: [1, 0, 0] }

/** A 100 x 60 x 40 mm box, its top front edge rounded at 0.5 mm; with
 *  `scale`, the rounded box as a component placed at that scale. */
function setup(scale?: number) {
  const scene = new Scene()
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [
    [0, 0],
    [0.1, 0],
    [0.1, 0.06],
    [0, 0.06],
  ]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  const box = scene.extrude_region(sketch, Array.from(scene.sketch_regions(sketch))[0], 0.04)
  const front = resolveHover(scene, down(0.05, 0.0002), { noPropagate: false, worldPerPixel: null })
  if (front.kind !== 'edge') throw new Error(`the front edge: ${front.kind}`)
  scene.blend_edges(
    box,
    JSON.stringify({ edges: front.chain.edges.map(String), profile: { kind: 'round', radius: 0.0005, segments: 6 }, corners: 'default' }),
  )
  if (scale !== undefined) {
    const instance = scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
    scene.transform_instance(instance, new Float64Array([scale, 0, 0, 0, 0, scale, 0, 0, 0, 0, scale, 0]))
  }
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
  return { scene, tool, group, hooks, box }
}

type Harness = ReturnType<typeof setup>

function segments(h: Harness): number {
  const line = h.group.getObjectByName('FilletHighlight') as LineSegments2 | undefined
  return line === undefined ? 0 : line.geometry.getAttribute('instanceStart').count
}

function click(h: Harness, ray: Ray, shift = false): void {
  h.tool.setShiftHeld(shift)
  h.tool.onPointerScreenMove(100, 100)
  h.tool.onPointerMove(null, ray)
  h.tool.onPointerDown(null, ray)
  h.tool.onPointerUp(null, ray)
  h.tool.setShiftHeld(false)
}

function type(h: Harness, text: string): void {
  for (const k of text) h.tool.onKey(key(k))
}

function enter(h: Harness): void {
  h.tool.onKey(key('Enter'))
}

function sizes(h: Harness): number[] {
  const rows = JSON.parse(h.scene.blend_features_json(h.box)) as Array<{ size: number; intact: boolean }>
  expect(rows.every((r) => r.intact)).toBe(true)
  return rows.map((r) => r.size).sort((a, b) => a - b)
}

function handleRay(h: Harness, size: number): Ray {
  const f = h.tool.gizmoHandle()
  if (f === null) throw new Error('no radius handle')
  return down(f.base[0] + f.axis[0] * size, f.base[1] + f.axis[1] * size)
}

/** Presses the radius handle, drags it to `size` and lets go. */
function drag(h: Harness, size: number): void {
  const m = h.tool.gizmoMarker({ kind: 'radius' })
  if (m === null) throw new Error('no radius marker')
  const at = down(m[0], m[1])
  h.tool.onPointerScreenMove(100, 100)
  h.tool.onPointerMove(null, at)
  h.tool.onPointerDown(null, at)
  h.tool.onPointerScreenMove(300, 100)
  h.tool.onPointerMove(null, handleRay(h, size))
  h.tool.onPointerUp(null, handleRay(h, size))
}

const toasts = (h: Harness): string[] => h.hooks.onToast.mock.calls.map((c) => String(c[0]))

describe('collected picks beside an earlier round', () => {
  it('collects the neighbor and the upright of one chain as two picks, and drops one clicked again', () => {
    const h = setup()
    click(h, NEIGHBOR, true)
    expect(h.tool.statusHint()).toMatch(/^8 edges picked/)
    click(h, UPRIGHT, true)
    // Both stand for the same eight edges until there is a size.
    expect(h.tool.statusHint()).toMatch(/^8 edges picked/)
    click(h, UPRIGHT, true)
    expect(h.tool.statusHint()).toMatch(/^8 edges picked/)
    click(h, NEIGHBOR, true)
    expect(h.tool.statusHint()).not.toMatch(/picked/)
  })

  it('makes a typed 1 mm on both at the largest size and says so', () => {
    const h = setup()
    click(h, NEIGHBOR, true)
    click(h, UPRIGHT, true)
    const depth = h.scene.undo_depth()
    type(h, '1')
    enter(h)
    expect(h.scene.undo_depth()).toBe(depth + 1)
    expect(toasts(h)).toEqual([])
    expect(h.tool.statusHint()).toBe('Fits up to 0.5 mm here. Made a 0.5 mm round.')
    for (const size of sizes(h)) expect(size).toBeCloseTo(0.0005, 8)
    expect(h.scene.object_solid(h.box)).toBe(true)
  })

  it.each(['0.1', '0.2', '0.3', '0.4', '0.5'])('builds both at %s mm', (size) => {
    const h = setup()
    click(h, NEIGHBOR, true)
    click(h, UPRIGHT, true)
    type(h, size)
    enter(h)
    expect(toasts(h)).toEqual([])
    const got = sizes(h)
    expect(got).toHaveLength(size === '0.5' ? got.length : 2)
    expect(got[0]).toBeCloseTo(Math.min(Number(size) / 1000, 0.0005), 8)
  })

  it('armed on both, a typed 1 mm shows the largest size and is made at it', () => {
    const h = setup()
    click(h, NEIGHBOR, true)
    click(h, UPRIGHT)
    expect(segments(h)).toBe(WHOLE)
    type(h, '1')
    expect(segments(h)).toBe(WHOLE)
    expect(h.tool.statusHint()).toMatch(/^Radius limited to 0\.5 mm /)
    const depth = h.scene.undo_depth()
    enter(h)
    expect(h.scene.undo_depth()).toBe(depth + 1)
    expect(toasts(h)).toEqual([])
    expect(h.tool.statusHint()).toBe('Fits up to 0.5 mm here. Made a 0.5 mm round.')
    for (const size of sizes(h)) expect(size).toBeCloseTo(0.0005, 8)
  })

  it('makes a typed size past the neighbor alone on that edge at its limit, and again on a retype', () => {
    const h = setup()
    click(h, NEIGHBOR)
    type(h, '900')
    expect(segments(h)).toBe(ALONE)
    const blend = vi.spyOn(h.scene, 'blend_edges')
    const made = /^Fits up to 39\.9 mm here\. Made a 39\.9 mm round\.$/
    const check = (): void => {
      expect(toasts(h)).toEqual([])
      expect(h.tool.statusHint()).toMatch(made)
      const spec = JSON.parse(blend.mock.calls[blend.mock.calls.length - 1][1]) as { edges: string[] }
      expect(spec.edges).toHaveLength(ALONE)
      expect(sizes(h)[1]).toBeGreaterThan(0.0399)
      expect(sizes(h)[1]).toBeLessThanOrEqual(0.04)
    }
    enter(h)
    check()
    type(h, '800')
    enter(h)
    check()
  })

  it('stops a drag on both at the largest size and builds it', () => {
    const h = setup()
    click(h, NEIGHBOR, true)
    click(h, UPRIGHT)
    drag(h, 0.01)
    expect(segments(h)).toBe(WHOLE)
    expect(h.hooks.onMeasurement).toHaveBeenLastCalledWith('0.5 mm')
    expect(h.tool.statusHint()).toMatch(/^Radius limited to 0\.5 mm /)
    enter(h)
    expect(toasts(h)).toEqual([])
    const got = sizes(h)
    expect(got[got.length - 1]).toBeCloseTo(0.0005, 8)
  })
})

describe('other picks beside an earlier round', () => {
  it('takes the shorter chains for a face pick of the top face at 1 mm', () => {
    const h = setup()
    click(h, down(0.02, 0.03))
    type(h, '1')
    enter(h)
    expect(toasts(h)).toEqual([])
    expect(Math.max(...sizes(h))).toBeCloseTo(0.001, 8)
  })

  it('builds the edge alone at 1 mm through a component instance', () => {
    const h = setup(1)
    click(h, NEIGHBOR)
    type(h, '1')
    expect(segments(h)).toBe(1)
    const spy = vi.spyOn(h.scene, 'blend_edges_in_component')
    enter(h)
    expect(toasts(h)).toEqual([])
    expect(spy).toHaveBeenCalledTimes(1)
    expect(Math.max(...sizes(h))).toBeCloseTo(0.001, 8)
  })

  it('chooses by world sizes inside a scaled instance', () => {
    // Placed twice as large, the earlier round reads 1 mm in the world.
    const h = setup(2)
    const near = down(0.0004, 0.06)
    click(h, near)
    type(h, '0.9')
    expect(segments(h)).toBe(WHOLE)
    h.tool.onKey(key('Backspace'))
    h.tool.onKey(key('Backspace'))
    h.tool.onKey(key('Backspace'))
    type(h, '2')
    expect(segments(h)).toBe(1)
    enter(h)
    expect(toasts(h)).toEqual([])
    expect(Math.max(...sizes(h))).toBeCloseTo(0.001, 8)
  })

  it('retypes a size that takes the other chain', () => {
    const h = setup()
    click(h, NEIGHBOR)
    type(h, '1')
    enter(h)
    expect(Math.max(...sizes(h))).toBeCloseTo(0.001, 8)
    type(h, '0.4')
    enter(h)
    expect(toasts(h)).toEqual([])
    const got = sizes(h)
    expect(got[0]).toBeCloseTo(0.0004, 8)
    expect(got[1]).toBeCloseTo(0.0005, 8)
  })

  it('takes exactly the edge with propagation off, asking for no chains', () => {
    const h = setup()
    const spy = vi.spyOn(h.scene, 'pick_candidates')
    h.tool.setCtrlHeld(true)
    click(h, NEIGHBOR)
    expect(segments(h)).toBe(1)
    expect(spy).not.toHaveBeenCalled()
  })

  it('asks for the chains once for a picked edge, not on every pointer move, and not on hover', () => {
    const h = setup()
    const spy = vi.spyOn(h.scene, 'pick_candidates')
    h.tool.onPointerMove(null, NEIGHBOR)
    expect(spy).not.toHaveBeenCalled()
    click(h, NEIGHBOR)
    drag(h, 0.0004)
    drag(h, 0.003)
    drag(h, 0.0002)
    drag(h, 0.2)
    type(h, '0.3')
    expect(spy).toHaveBeenCalledTimes(1)
  })
})

describe('grips beside an earlier round', () => {
  const stop = (h: Harness, end: 'start' | 'end') => h.tool.gizmoMarker({ kind: 'stop', end })

  /** Arms the neighbor at 0.4 mm (the whole chain) and sets the stop at the
   *  neighbor's far end (y = 60 mm) 10 mm in. */
  function armWithStop(h: Harness): 'start' | 'end' {
    click(h, NEIGHBOR)
    type(h, '0.4')
    expect(segments(h)).toBe(WHOLE)
    const end = (['start', 'end'] as const).find((e) => Math.abs((stop(h, e)?.[1] ?? 0) - 0.06) < 1e-4)
    if (end === undefined) throw new Error('no stop grip at the far end')
    for (let i = 0; i < (end === 'start' ? 1 : 2); i++) h.tool.onKey(key('Tab'))
    expect(h.tool.measurementLabel()).toBe('Stop')
    type(h, '10')
    enter(h)
    expect(stop(h, end)?.[1]).toBeCloseTo(0.05, 6)
    return end
  }

  function retypeRadius(h: Harness, from: string, to: string): void {
    for (let i = 0; i < from.length; i++) h.tool.onKey(key('Backspace'))
    type(h, to)
  }

  const stopAt = (h: Harness, y: number): boolean =>
    (['start', 'end'] as const).some((e) => {
      const p = stop(h, e)
      return p !== null && Math.abs(p[0]) < 1e-3 && Math.abs(p[1] - y) < 1e-6 && Math.abs(p[2] - 0.04) < 1e-3
    })

  it('keeps a stop where it is when the size takes the edge alone, and builds', () => {
    const h = setup()
    armWithStop(h)
    retypeRadius(h, '0.4', '1')
    expect(segments(h)).toBe(1)
    expect(stopAt(h, 0.05)).toBe(true)
    const spy = vi.spyOn(h.scene, 'blend_edges')
    enter(h)
    expect(toasts(h)).toEqual([])
    const spec = JSON.parse(spy.mock.calls[0][1] as string) as { edges: string[]; stops: { start: number; end: number } }
    expect(spec.edges).toHaveLength(1)
    expect(spec.stops.start + spec.stops.end).toBeCloseTo(0.01, 6)
    expect(Math.max(...sizes(h))).toBeCloseTo(0.001, 8)
  })

  it('brings back a stop the shorter chain had no room for', () => {
    const h = setup()
    click(h, NEIGHBOR)
    type(h, '0.4')
    // The stop at the far end of the upright, 5 mm up from z = 0.
    const end = (['start', 'end'] as const).find((e) => Math.abs(stop(h, e)?.[2] ?? 1) < 1e-3)
    if (end === undefined) throw new Error('no stop grip under the upright')
    for (let i = 0; i < (end === 'start' ? 1 : 2); i++) h.tool.onKey(key('Tab'))
    type(h, '5')
    enter(h)
    const before = stop(h, end)
    expect(before?.[2]).toBeCloseTo(0.005, 3)
    retypeRadius(h, '0.4', '1')
    expect(segments(h)).toBe(1)
    retypeRadius(h, '1', '0.4')
    expect(segments(h)).toBe(WHOLE)
    expect(stop(h, end)?.[2]).toBeCloseTo(before?.[2] ?? 0, 6)
  })
})
