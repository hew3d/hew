/**
 * A drag past the widest a custom profile can be made, through the real
 * compiled kernel (a Preview build). The kernel preview does not hold a
 * custom profile at its limit, so the tool asks `max_blend_size` once, when
 * a preview is first refused `ProfileTooWide`, and then previews at that
 * width: the status names the limit and later moves ask for no more.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { FilletTool, type FilletHooks } from './FilletTool'
import { resetFilletSettingsForTest, setFilletProfile, type FilletProfile } from './filletSettings'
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
  setFilletProfile(LOPSIDED)
})

afterEach(() => {
  setLengthUnit('m')
})

/** A flat cut twice as deep on face B as on face A, so the widest it can be
 *  made depends on which face is A. */
const LOPSIDED: FilletProfile = {
  kind: 'shape',
  id: 'test:lopsided',
  name: 'Lopsided',
  shape: { b: 2, segs: [{ kind: 'line', to: [0, 2] }] },
}

const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })
const front = (x: number, z: number): Ray => ({ origin: [x, -10, z], direction: [0, 1, 0] })
const key = (k: string): KeyboardEvent => ({ key: k }) as KeyboardEvent

/** The top front edge of a box, picked on its top face or its front face. */
const BOX_TOP = down(0.5, 0.004)
const PLATE_TOP = down(0.05, 0.0002)
const PLATE_FRONT = front(0.05, 0.0048)

function makeBox(scene: Scene, w: number, d: number, h: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [
    [0, 0],
    [w, 0],
    [w, d],
    [0, d],
  ]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, Array.from(scene.sketch_regions(sketch))[0], h)
}

/** A 100 x 60 plate 5 mm thick. The profile takes 5 mm of width with the
 *  front face as A and 2.5 mm with the top face as A. */
const makePlate = (scene: Scene): bigint => makeBox(scene, 0.1, 0.06, 0.005)

/** A 5 mm disk of radius 50: its two rims are all its sharp edges. */
function makeDisk(scene: Scene): bigint {
  const r = 0.05
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  scene.sketch_begin_curve_with(sketch, 0, 0, 0, r)
  const n = 32
  for (let i = 0; i < n; i++) {
    const a0 = (2 * Math.PI * i) / n
    const a1 = (2 * Math.PI * (i + 1)) / n
    scene.sketch_add_segment(sketch, r * Math.cos(a0), r * Math.sin(a0), 0, r * Math.cos(a1), r * Math.sin(a1), 0)
  }
  scene.sketch_end_curve(sketch)
  return scene.extrude_region(sketch, Array.from(scene.sketch_regions(sketch))[0], 0.005)
}

function setup() {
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
  const tool = new FilletTool(scene, group, hooks as unknown as FilletHooks, { schedule: (cb) => cb() })
  return { scene, tool, group, hooks }
}

type Harness = ReturnType<typeof setup>

/** Press and let go in place: picks the edge and leaves the handle down. */
function click(h: Harness, ray: Ray): void {
  h.tool.onPointerScreenMove(100, 100)
  h.tool.onPointerMove(null, ray)
  h.tool.onPointerDown(null, ray)
  h.tool.onPointerUp(null, ray)
}

/** Picks up the radius handle and returns a function that moves it to a
 *  width, holding it. */
function grabHandle(h: Harness): (width: number) => void {
  const m = h.tool.gizmoMarker({ kind: 'radius' })
  const f = h.tool.gizmoHandle()
  if (m === null || f === null) throw new Error('no radius handle')
  h.tool.onPointerScreenMove(500, 500)
  h.tool.onPointerMove(null, down(m[0], m[1]))
  h.tool.onPointerDown(null, down(m[0], m[1]))
  let x = 700
  return (width) => {
    h.tool.onPointerScreenMove((x += 10), 500)
    h.tool.onPointerMove(null, down(f.base[0] + f.axis[0] * width, f.base[1] + f.axis[1] * width))
  }
}

interface Ask {
  call: 'blend_preview' | 'blend_preview_typed' | 'max_blend_size'
  width: number
  primary: string | undefined
  /** The thrown message of a refused ask, else null. */
  refused: string | null
  answer: unknown
}

/** Records every preview and limit request from here on. `limit`, where
 *  given, answers `max_blend_size` in the kernel's place. */
function record(scene: Scene, limit?: () => number): Ask[] {
  const asked: Ask[] = []
  for (const call of ['blend_preview', 'blend_preview_typed', 'max_blend_size'] as const) {
    const real = scene[call].bind(scene) as (object: bigint, spec: string) => unknown
    vi.spyOn(scene, call).mockImplementation(((object: bigint, spec: string) => {
      const { profile, primary } = JSON.parse(spec) as { profile: { width: number }; primary?: string }
      const ask: Ask = { call, width: profile.width, primary, refused: null, answer: undefined }
      asked.push(ask)
      try {
        ask.answer = call === 'max_blend_size' && limit !== undefined ? limit() : real(object, spec)
      } catch (err) {
        ask.refused = err instanceof Error ? err.message : String(err)
        throw err
      }
      return ask.answer
    }) as never)
  }
  return asked
}

const limitAsks = (asked: Ask[]): Ask[] => asked.filter((a) => a.call === 'max_blend_size')
const previews = (asked: Ask[]): Ask[] => asked.filter((a) => a.call !== 'max_blend_size')
const refusedPreviews = (asked: Ask[]): Ask[] => previews(asked).filter((a) => a.refused !== null)

const faceAt = (scene: Scene, ray: Ray): string => {
  const hit = scene.pick_face(...ray.origin, ...ray.direction)
  if (hit === undefined) throw new Error('no face there')
  return String(hit.face())
}

/** A shown length in mm is `limit` meters, to the digits it is written in. */
function expectLimit(shown: string | undefined, limit: number): void {
  expect(Math.abs(Number(shown) - limit * 1000)).toBeLessThanOrEqual(0.11)
}

/** The preview shows the shape held at `limit` meters and says so. */
function expectHeldAt(h: Harness, limit: number): void {
  expect(h.tool.statusHint()).toMatch(/^Width limited to [\d.]+ mm /)
  expectLimit(/limited to ([\d.]+) mm/.exec(h.tool.statusHint())?.[1], limit)
  expect(h.group.getObjectByName('FilletPatch')).toBeDefined()
}

/** Drags past the limit and on, then checks what was asked: one refused
 *  preview, one limit request, and after it previews at the limit only. */
function dragPast(h: Harness, asked: Ask[], move: (width: number) => void, limit: number, past: number[]): void {
  for (const width of past) {
    const before = asked.length
    move(width)
    expectHeldAt(h, limit)
    // The readout shows the width that will be made.
    expectLimit(/([\d.]+) mm/.exec(String(h.hooks.onMeasurement.mock.lastCall?.[0]))?.[1], limit)
    const now = previews(asked.slice(before))
    expect(now.length).toBeGreaterThan(0)
    for (const a of now.filter((p) => p.refused === null)) expect(a.width).toBeCloseTo(limit, 6)
  }
  expect(refusedPreviews(asked)).toHaveLength(1)
  expect(limitAsks(asked)).toHaveLength(1)
  const answered = asked.indexOf(limitAsks(asked)[0])
  for (const a of previews(asked.slice(answered + 1))) {
    expect(a.refused).toBeNull()
    expect(a.width).toBeCloseTo(limit, 6)
  }
}

describe('Fillet: a drag past the widest a custom profile can be made', () => {
  it('asks for the limit once and previews at it on every later move', () => {
    const h = setup()
    makeBox(h.scene, 1, 1, 0.5)
    const face = faceAt(h.scene, BOX_TOP)
    const asked = record(h.scene)
    click(h, BOX_TOP)
    const move = grabHandle(h)
    move(0.05)
    expect(limitAsks(asked)).toHaveLength(0)
    // Twice as deep on the 500 mm front face as on the top face.
    dragPast(h, asked, move, 0.25, [0.4, 0.45, 0.5, 0.42])
    expect(limitAsks(asked)[0].primary).toBe(face)
    expect(limitAsks(asked)[0].answer).toBeCloseTo(0.25, 6)
  })

  it('does the same with no face under the pointer', () => {
    const h = setup()
    const disk = makeDisk(h.scene)
    // The kernel's own answer for both rims with no face named: which side
    // each rim takes, and so the width, is the kernel's to say.
    const limit = h.scene.max_blend_size(
      disk,
      JSON.stringify({
        edges: Array.from(h.scene.object_sharp_edges(disk), String),
        profile: { kind: 'custom', shape: (LOPSIDED as { shape: unknown }).shape, width: 0.02, arc_segments: 4 },
        corners: 'default',
      }),
    )
    expect(limit).toBeGreaterThan(0)
    expect(limit).toBeLessThan(0.02)
    const asked = record(h.scene)
    // The arming width is already past the limit here.
    h.tool.setSelection([{ kind: 'object', id: disk }])
    const move = grabHandle(h)
    dragPast(h, asked, move, limit, [0.02, 0.025, 0.03, 0.022])
    expect(limitAsks(asked)[0].primary).toBeUndefined()
    expect(limitAsks(asked)[0].answer).toBeCloseTo(limit, 6)
  })

  it('holds each pick at the limit of the face it was made on', () => {
    const h = setup()
    makePlate(h.scene)
    const onFront = faceAt(h.scene, PLATE_FRONT)
    const onTop = faceAt(h.scene, PLATE_TOP)
    const asked = record(h.scene)
    click(h, PLATE_FRONT)
    dragPast(h, asked, grabHandle(h), 0.005, [0.02, 0.025])
    expect(limitAsks(asked)[0].primary).toBe(onFront)

    h.tool.onKey(key('Escape'))
    h.tool.onKey(key('Escape'))
    asked.length = 0
    click(h, PLATE_TOP)
    dragPast(h, asked, grabHandle(h), 0.0025, [0.02, 0.025])
    expect(limitAsks(asked)[0].primary).toBe(onTop)
  })

  it('shows a typed width past the limit at the limit', () => {
    const h = setup()
    makePlate(h.scene)
    click(h, PLATE_FRONT)
    h.tool.onKey(key('9'))
    expectHeldAt(h, 0.005)
  })

  it('commits at the limit it already has, without asking again', () => {
    const h = setup()
    const plate = makePlate(h.scene)
    const asked = record(h.scene)
    click(h, PLATE_FRONT)
    const move = grabHandle(h)
    move(0.02)
    move(0.025)
    h.tool.onKey(key('Enter'))
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    const made = JSON.parse(h.scene.blend_features_json(plate)) as Array<{ size: number }>
    expect(made).toHaveLength(1)
    expect(made[0].size).toBeCloseTo(0.005, 5)
    expect(h.tool.statusHint()).toMatch(/^Fits up to [\d.]+ mm here\. Made a [\d.]+ mm profile\.$/)
    expect(limitAsks(asked)).toHaveLength(1)
  })

  it.each([
    [
      'the search refuses',
      (): number => {
        throw new Error('ProfileTooWide: the profile needs 0.02; 0 is available')
      },
    ],
    ['the search gives no size', (): number => 0],
  ])('asks only once where no width fits (%s)', (_name, limit) => {
    const h = setup()
    makePlate(h.scene)
    const asked = record(h.scene, limit)
    click(h, PLATE_FRONT)
    const move = grabHandle(h)
    for (const width of [0.02, 0.025, 0.03, 0.02]) {
      move(width)
      // Today's refused status stays.
      expect(h.tool.statusHint()).toBe(`This profile needs ${width * 1000} mm; 5 mm is available.`)
      expect(h.group.getObjectByName('FilletPatch')).toBeUndefined()
    }
    expect(limitAsks(asked)).toHaveLength(1)
  })
})
