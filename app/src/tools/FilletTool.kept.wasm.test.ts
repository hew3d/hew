/**
 * FilletTool: a typed entry keeps every character it is given, and text that
 * cannot be read commits nothing.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { FilletTool, SLOW_PREVIEW_HINT, SLOW_PREVIEW_MS, type FilletHooks } from './FilletTool'
import { i18n } from '@lingui/core'
import { BUSY_REFUSED } from '../busyCard'
import { arcSegments } from './arcMath'
import { BLEND_CHANGED_HINT } from './fillet/hints'
import { kernelErrorMessage } from '../kernelErrors'
import { resolveHover } from './filletPick'
import { clampBlendSegments } from './filletMath'
import { resetFilletSettingsForTest, getFilletCornerOnly, getFilletMeasurementLabelOverride, getFilletSettings, setFilletProfile, setFilletCorners, setFilletSegmentsOverride } from './filletSettings'
import type { Ray } from '../viewport/math'
import { setLengthUnit, typedReadout } from '../settings/units'
import { describeEndedWindow } from '../test/endedWindowSuite'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

/** A square [0,w]x[0,d] on the ground extruded `h`. */
function makeBox(scene: Scene, w: number, d: number, h: number, x0 = 0, y0 = 0): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [
    [x0, y0],
    [x0 + w, y0],
    [x0 + w, y0 + d],
    [x0, y0 + d],
  ]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  const regions = Array.from(scene.sketch_regions(sketch))
  return scene.extrude_region(sketch, regions[0], h)
}

/** A circle of radius `r` about the origin (32 facets, an analytic circle)
 *  extruded `h`: a cylinder whose wall is one curved face with tangent seams. */
function makeCylinder(scene: Scene, r: number, h: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  scene.sketch_begin_curve_with(sketch, 0, 0, 0, r)
  const n = 32
  for (let i = 0; i < n; i++) {
    const a0 = (2 * Math.PI * i) / n
    const a1 = (2 * Math.PI * (i + 1)) / n
    scene.sketch_add_segment(sketch, r * Math.cos(a0), r * Math.sin(a0), 0, r * Math.cos(a1), r * Math.sin(a1), 0)
  }
  scene.sketch_end_curve(sketch)
  const regions = Array.from(scene.sketch_regions(sketch))
  return scene.extrude_region(sketch, regions[0], h)
}

const RESIZE_HINT = 'Click to resize this fillet. Delete to remove it.'

/** A ray from straight above (x, y) looking down. */
const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })
/** A ray from the front looking along +y at height z, x. */
const front = (x: number, z: number): Ray => ({ origin: [x, -10, z], direction: [0, 1, 0] })

interface Harness {
  scene: Scene
  tool: FilletTool
  group: THREE.Group
  hooks: {
    onCommit: ReturnType<typeof vi.fn>
    onSketchChange: ReturnType<typeof vi.fn>
    onToast: ReturnType<typeof vi.fn>
    onMeasurement: ReturnType<typeof vi.fn>
    requestRender: ReturnType<typeof vi.fn>
    setFaceMask: ReturnType<typeof vi.fn>
    clearFaceMask: ReturnType<typeof vi.fn>
  }
}

function setup(now?: () => number): Harness {
  const scene = new Scene()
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
  const tool = new FilletTool(scene, group, hooks as unknown as FilletHooks, { schedule: (cb) => cb(), now })
  return { scene, tool, group, hooks }
}

const key = (k: string): KeyboardEvent => ({ key: k }) as KeyboardEvent

/** A click: press and release in place (an arming press lets the handle go). */
function click(h: Harness, ray: Ray, screen: [number, number]): void {
  h.tool.onPointerScreenMove(screen[0], screen[1])
  h.tool.onPointerMove(null, ray)
  h.tool.onPointerDown(null, ray)
  h.tool.onPointerUp(null, ray)
}

/** A ray from above through the point `size` along the radius handle's axis. */
function handleRay(h: Harness, size: number): Ray {
  const f = h.tool.gizmoHandle()
  if (f === null) throw new Error('no radius handle')
  return down(f.base[0] + f.axis[0] * size, f.base[1] + f.axis[1] * size)
}

/** A ray from above through the radius handle where it is now. */
function handleHereRay(h: Harness): Ray {
  const m = h.tool.gizmoMarker({ kind: 'radius' })
  if (m === null) throw new Error('no radius marker')
  return down(m[0], m[1])
}

/** Press on the radius handle (held until `releaseHandle`). */
function pressHandle(h: Harness, screen: [number, number]): void {
  const ray = handleHereRay(h)
  h.tool.onPointerScreenMove(screen[0], screen[1])
  h.tool.onPointerMove(null, ray)
  h.tool.onPointerDown(null, ray)
}

/** Move the held handle to `size`. */
function moveHandle(h: Harness, size: number, screen: [number, number]): void {
  h.tool.onPointerScreenMove(screen[0], screen[1])
  h.tool.onPointerMove(null, handleRay(h, size))
}

function releaseHandle(h: Harness, size: number): void {
  h.tool.onPointerUp(null, handleRay(h, size))
}

/** Press the handle, drag it to `size`, let go. */
function dragHandle(h: Harness, size: number, from: [number, number], to: [number, number]): void {
  pressHandle(h, from)
  moveHandle(h, size, to)
  releaseHandle(h, size)
}

beforeEach(() => {
  resetFilletSettingsForTest()
  setLengthUnit('mm')
})

afterEach(() => {
  setLengthUnit('m')
})

const UNREADABLE = ['1,000.5', '1.2.3']

const box = (h: Harness) => h.hooks.onMeasurement.mock.calls.at(-1)![0] as string
const type = (h: Harness, text: string) => {
  for (const k of text) h.tool.onKey(key(k))
}
const rows = (h: Harness, o: bigint) => JSON.parse(h.scene.blend_features_json(o)) as Array<{ size: number }>

/** Enter commits nothing; the entry is still there for Backspace to edit. */
function expectKept(h: Harness, text: string): void {
  expect(box(h)).toContain(text)
  const depth = h.scene.undo_depth()
  h.tool.onKey(key('Enter'))
  expect(h.scene.undo_depth()).toBe(depth)
  h.tool.onKey(key('Backspace'))
  expect(box(h)).toContain(text.slice(0, -1))
}

describe.each(UNREADABLE)('FilletTool, typed %s', (text) => {
  it('armed pick', () => {
    const h = setup()
    makeBox(h.scene, 1, 1, 0.5)
    click(h, down(0.5, 0.004), [100, 100])
    type(h, text)
    expectKept(h, text)
  })

  it('retype after a commit', () => {
    const h = setup()
    const o = makeBox(h.scene, 1, 1, 0.5)
    click(h, down(0.5, 0.004), [100, 100])
    type(h, '10')
    h.tool.onKey(key('Enter'))
    type(h, text)
    expectKept(h, text)
    expect(rows(h, o)[0].size).toBeCloseTo(0.01, 9)
  })

  it('collected edges', () => {
    const h = setup()
    makeBox(h.scene, 1, 1, 0.5)
    h.tool.setShiftHeld(true)
    click(h, down(0.5, 0.004), [100, 100])
    click(h, down(0.5, 0.996), [100, 200])
    h.tool.setShiftHeld(false)
    type(h, text)
    expectKept(h, text)
  })
})
