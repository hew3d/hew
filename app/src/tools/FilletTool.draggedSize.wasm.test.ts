/**
 * A dragged size is exactly the size the measurement box shows, in every
 * unit and precision, for the preview, the pick and the commit, through the
 * real compiled kernel (a Preview build).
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
import {
  getPrecision,
  parseLengthToMeters,
  setLengthUnit,
  setPrecision,
  type LengthFormat,
} from '../settings/units'
import type { Precision } from '../units/lengthFormat'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

let saved: Array<[LengthFormat, Precision]> = []

beforeEach(() => {
  resetFilletSettingsForTest()
  saved = (['m', 'cm', 'mm', 'arch', 'frac_in', 'dec_in'] as const).map((f) => [f, getPrecision(f)])
  setLengthUnit('mm')
})

afterEach(() => {
  for (const [f, p] of saved) setPrecision(p, f)
  setLengthUnit('m')
})

const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })
const key = (k: string): KeyboardEvent => ({ key: k }) as KeyboardEvent

/** On the top face just inside the edge at x = 0, which runs along y. */
const NEIGHBOR = down(0.0002, 0.03)

/** A 100 x 60 x 40 mm box; with `round`, its top front edge rounded at that
 *  radius (meters); `grow` scales the box. */
function setup(round?: number, grow = 1) {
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
    scene.sketch_add_segment(sketch, a[0] * grow, a[1] * grow, 0, b[0] * grow, b[1] * grow, 0)
  }
  const box = scene.extrude_region(sketch, Array.from(scene.sketch_regions(sketch))[0], 0.04 * grow)
  if (round !== undefined) {
    const front = resolveHover(scene, down(0.05 * grow, 0.0002), { noPropagate: false, worldPerPixel: null })
    if (front.kind !== 'edge') throw new Error(`the front edge: ${front.kind}`)
    scene.blend_edges(
      box,
      JSON.stringify({ edges: front.chain.edges.map(String), profile: { kind: 'round', radius: round, segments: 6 }, corners: 'default' }),
    )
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

function click(h: Harness, ray: Ray): void {
  h.tool.onPointerScreenMove(100, 100)
  h.tool.onPointerMove(null, ray)
  h.tool.onPointerDown(null, ray)
  h.tool.onPointerUp(null, ray)
}

function type(h: Harness, text: string): void {
  for (const k of text) h.tool.onKey(key(k))
}

function handleRay(h: Harness, size: number): Ray {
  const f = h.tool.gizmoHandle()
  if (f === null) throw new Error('no radius handle')
  return down(f.base[0] + f.axis[0] * size, f.base[1] + f.axis[1] * size)
}

/** Presses the edge under `at`, drags the radius handle that press holds to
 *  `size` and lets go. */
function drag(h: Harness, size: number, at: Ray = NEIGHBOR): void {
  h.tool.onPointerScreenMove(100, 100)
  h.tool.onPointerMove(null, at)
  h.tool.onPointerDown(null, at)
  h.tool.onPointerScreenMove(300, 100)
  h.tool.onPointerMove(null, handleRay(h, size))
  h.tool.onPointerUp(null, handleRay(h, size))
}

const readout = (h: Harness): string => String(h.hooks.onMeasurement.mock.calls.at(-1)?.[0])

function rows(h: Harness): Array<{ size: number; intact: boolean }> {
  return JSON.parse(h.scene.blend_features_json(h.box)) as Array<{ size: number; intact: boolean }>
}

interface Spec {
  profile: { radius: number }
  stops?: { start: number; end: number }
}
const specArg = (calls: unknown[][], i: number): Spec => JSON.parse(calls.at(-1)?.[i] as string) as Spec

describe('a dragged size beside an earlier round', () => {
  it('a hair past the earlier size takes the same chain and builds the same as typing it', () => {
    const typed = setup(0.005)
    click(typed, NEIGHBOR)
    type(typed, '5')
    const whole = segments(typed)
    typed.tool.onKey(key('Enter'))

    const h = setup(0.005)
    const preview = vi.spyOn(h.scene, 'blend_preview')
    drag(h, 0.005000008)
    expect(readout(h)).toBe('5 mm')
    expect(specArg(preview.mock.calls, 1).profile.radius).toBe(parseLengthToMeters('5 mm'))
    expect(segments(h)).toBe(whole)
    const commit = vi.spyOn(h.scene, 'blend_edges')
    h.tool.onKey(key('Enter'))
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    expect(specArg(commit.mock.calls, 1).profile.radius).toBe(parseLengthToMeters('5 mm'))
    expect(rows(h)).toEqual(rows(typed))
  })
})

describe('a dragged size in each unit and precision', () => {
  const cases: Array<[LengthFormat, Precision, number]> = [
    ['mm', 1, 0.00512345],
    ['mm', 'exact', 0.005000000300001],
    ['m', 3, 0.0051234],
    ['cm', 2, 0.00512345],
    ['dec_in', 3, 0.00512345],
    ['frac_in', 16, 0.00512345],
    ['arch', 64, 0.00512345],
    ['arch', 'exact', 0.00512345],
  ]

  it.each(cases)('%s at precision %s previews and commits what the box reads', (unit, precision, raw) => {
    setLengthUnit(unit)
    setPrecision(precision, unit)
    const h = setup()
    const preview = vi.spyOn(h.scene, 'blend_preview')
    drag(h, raw)
    const shown = parseLengthToMeters(readout(h))
    expect(shown).not.toBeNull()
    expect(specArg(preview.mock.calls, 1).profile.radius).toBe(shown)
    const commit = vi.spyOn(h.scene, 'blend_edges')
    h.tool.onKey(key('Enter'))
    expect(specArg(commit.mock.calls, 1).profile.radius).toBe(shown)
  })

  it('reads feet and inches', () => {
    setLengthUnit('arch')
    setPrecision(16, 'arch')
    const h = setup()
    h.scene.scene_undo().free()
    const sketch = h.scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    const c: Array<[number, number]> = [
      [0, 0],
      [2, 0],
      [2, 2],
      [0, 2],
    ]
    for (let i = 0; i < 4; i++) {
      const a = c[i]
      const b = c[(i + 1) % 4]
      h.scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
    }
    h.scene.extrude_region(sketch, Array.from(h.scene.sketch_regions(sketch))[0], 1)
    drag(h, 0.3556321, down(0.002, 1))
    expect(readout(h)).toBe(`1' 2"`)
    const commit = vi.spyOn(h.scene, 'blend_edges')
    h.tool.onKey(key('Enter'))
    expect(specArg(commit.mock.calls, 1).profile.radius).toBe(parseLengthToMeters(`1' 2"`))
  })

  it('never becomes zero when the precision is coarser than the size', () => {
    setPrecision(0, 'mm')
    const h = setup()
    drag(h, 0.0002)
    const commit = vi.spyOn(h.scene, 'blend_edges')
    h.tool.onKey(key('Enter'))
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    expect(specArg(commit.mock.calls, 1).profile.radius).toBeCloseTo(0.0002, 9)
  })

  it('stays at or under the limit, and builds, when the shown step would pass it', () => {
    setLengthUnit('cm')
    setPrecision(0, 'cm')
    // The earlier round leaves the neighbor short of 40 mm.
    const h = setup(0.0005)
    drag(h, 0.0397)
    const commit = vi.spyOn(h.scene, 'blend_edges')
    h.tool.onKey(key('Enter'))
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    const radius = specArg(commit.mock.calls, 1).profile.radius
    expect(radius).toBeLessThanOrEqual(0.04)
    expect(radius).toBeGreaterThan(0.039)
  })

  it('applies to the size a fresh pick starts at', () => {
    const h = setup(0.005)
    click(h, NEIGHBOR)
    const shown = parseLengthToMeters(readout(h))
    const commit = vi.spyOn(h.scene, 'blend_edges')
    h.tool.onKey(key('Enter'))
    expect(specArg(commit.mock.calls, 1).profile.radius).toBe(shown)
  })

  it('keeps a typed size exact', () => {
    const h = setup()
    click(h, NEIGHBOR)
    type(h, '5.000008')
    const commit = vi.spyOn(h.scene, 'blend_edges')
    h.tool.onKey(key('Enter'))
    expect(specArg(commit.mock.calls, 1).profile.radius).toBe(parseLengthToMeters('5.000008 mm'))
  })

  it('applies to resizing a blend by its handle', () => {
    const h = setup(0.05, 10)
    click(h, { origin: [0.5, -10, 0.385], direction: [0, 1, 0] })
    const resize = vi.spyOn(h.scene, 'resize_blend')
    const f = h.tool.gizmoHandle()
    if (f === null) throw new Error('no radius handle')
    const m = h.tool.gizmoMarker({ kind: 'radius' })
    if (m === null) throw new Error('no radius marker')
    const side = (p: readonly number[]): Ray => ({ origin: [10, p[1], p[2]], direction: [-1, 0, 0] })
    const to = [0, 1, 2].map((i) => f.base[i] + f.axis[i] * 0.080000007)
    h.tool.onPointerScreenMove(100, 100)
    h.tool.onPointerMove(null, side(m))
    h.tool.onPointerDown(null, side(m))
    h.tool.onPointerScreenMove(300, 100)
    h.tool.onPointerMove(null, side(to))
    h.tool.onPointerUp(null, side(to))
    expect(readout(h)).toBe('80 mm')
    h.tool.onKey(key('Enter'))
    expect((JSON.parse(resize.mock.calls[0][2] as string) as { radius: number }).radius).toBe(parseLengthToMeters('80 mm'))
  })

  it('applies to a stop grip dragged along the edge', () => {
    const h = setup()
    click(h, NEIGHBOR)
    type(h, '2')
    const end = (['start', 'end'] as const).find((e) => Math.abs((h.tool.gizmoMarker({ kind: 'stop', end: e })?.[1] ?? 0) - 0.06) < 1e-4)
    if (end === undefined) throw new Error('no stop grip at the far end')
    const m = h.tool.gizmoMarker({ kind: 'stop', end })!
    h.tool.onPointerScreenMove(100, 100)
    h.tool.onPointerMove(null, down(m[0], m[1]))
    h.tool.onPointerDown(null, down(m[0], m[1]))
    h.tool.onPointerScreenMove(300, 100)
    h.tool.onPointerMove(null, down(m[0], 0.05000008))
    const shown = parseLengthToMeters(readout(h))!
    h.tool.onPointerUp(null, down(m[0], 0.05000008))
    const commit = vi.spyOn(h.scene, 'blend_edges')
    h.tool.onKey(key('Enter'))
    expect(specArg(commit.mock.calls, 1).stops?.[end]).toBeCloseTo(shown, 15)
  })
})

/** A 1 x 0.6 x 0.4 m box with its top front edge rounded at `round`, that
 *  blend open for editing and its handle pressed. */
function editHeld(round: number) {
  const h = setup(round, 10)
  click(h, { origin: [0.5, -10, 0.4 - round * 0.3], direction: [0, 1, 0] })
  const f = h.tool.gizmoHandle()
  const m = h.tool.gizmoMarker({ kind: 'radius' })
  if (f === null || m === null) throw new Error('no radius handle')
  const side = (p: readonly number[]): Ray => ({ origin: [10, p[1], p[2]], direction: [-1, 0, 0] })
  const to = (size: number): Ray => side([0, 1, 2].map((i) => f.base[i] + f.axis[i] * size))
  h.tool.onPointerScreenMove(100, 100)
  h.tool.onPointerMove(null, side(m))
  h.tool.onPointerDown(null, side(m))
  const move = (size: number, x: number): void => {
    h.tool.onPointerScreenMove(x, 100)
    h.tool.onPointerMove(null, to(size))
  }
  const release = (size: number): void => h.tool.onPointerUp(null, to(size))
  return { h, move, release }
}

describe('a dragged resize of a blend', () => {
  it('past the limit commits the limit the preview showed', () => {
    const { h, move, release } = editHeld(0.05)
    move(0.9, 300)
    release(0.9)
    expect(h.tool.statusHint()).toMatch(/limited to/)
    h.tool.onKey(key('Enter'))
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    const [row] = rows(h)
    expect(row.size).toBeGreaterThan(0.3)
    expect(row.size).toBeLessThanOrEqual(0.4)
  })

  it.each([0.050000008, 0.0500303])('that comes back to what the box read at the start changes nothing (%s)', (back) => {
    const { h, move, release } = editHeld(0.050000008)
    const resize = vi.spyOn(h.scene, 'resize_blend')
    move(0.08, 300)
    move(back, 100.5)
    h.tool.onPointerScreenMove(300, 100)
    release(back)
    h.tool.onKey(key('Enter'))
    expect(resize).not.toHaveBeenCalled()
    expect(rows(h)[0].size).toBeCloseTo(0.050000008, 12)
  })

  it('past the limit by typing resizes to the limit and says so', () => {
    const { h, move, release } = editHeld(0.05)
    move(0.06, 300)
    release(0.06)
    type(h, '900')
    h.tool.onKey(key('Enter'))
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    expect(h.tool.statusHint()).toMatch(/^Fits up to (\S+ \S+) here\. Made an? \1 round\.$/)
    const [row] = rows(h)
    expect(row.size).toBeGreaterThan(0.3)
    expect(row.size).toBeLessThanOrEqual(0.4)
  })
})

describe('a radius point dragged onto another', () => {
  it('stays the one being dragged', () => {
    setPrecision(0, 'mm')
    const h = setup(undefined, 10)
    click(h, down(0.002, 0.3))
    type(h, '20')
    const internals = h.tool as unknown as {
      c: {
        stage: { grips: { stops: object; handles: Array<{ at: number; radius: number }> } }
        size: { refreshGripMarkers(): void }
      }
    }
    internals.c.stage.grips = { ...internals.c.stage.grips, handles: [{ at: 0.2, radius: 0.02 }, { at: 0.4, radius: 0.03 }] }
    internals.c.size.refreshGripMarkers()
    const a = h.tool.gizmoMarker({ kind: 'handlePos', index: 0 })
    const b = h.tool.gizmoMarker({ kind: 'handlePos', index: 1 })
    if (a === null || b === null) throw new Error('no radius points')
    const to = (y: number): void => {
      h.tool.onPointerScreenMove(300, 100)
      h.tool.onPointerMove(null, down(b[0], y))
    }
    h.tool.onPointerScreenMove(100, 100)
    h.tool.onPointerMove(null, down(b[0], b[1]))
    h.tool.onPointerDown(null, down(b[0], b[1]))
    to(a[1] + 0.0001)
    to(b[1] + (b[1] - a[1]) / 2)
    const handles = internals.c.stage.grips.handles
    expect(handles.find((x) => x.radius === 0.02)?.at).toBeCloseTo(0.2, 9)
    expect(handles.find((x) => x.radius === 0.03)?.at).toBeCloseTo(0.5, 9)
  })
})
