/**
 * Which face the Fillet tool names as a blend's side, through the real
 * compiled kernel (a Preview build). A custom profile and an uneven chamfer
 * take their side from the face under the pointer at the pick. With none
 * there (select-all, a prior selection) the spec names no face and the
 * kernel decides. The buildability probe, the previews, the size limits and
 * the commit all ask with the same side.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { FilletTool, type FilletHooks } from './FilletTool'
import { readChain, resolveHover } from './filletPick'
import { resetFilletSettingsForTest, setFilletProfile, type FilletProfile } from './filletSettings'
import { ChainPlans } from './fillet/chains'
import { limitKey, specJson } from './fillet/spec'
import type { Pick, Sized, SolidTarget } from './fillet/types'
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

/** A custom profile with two different sides: a flat cut twice as deep on
 *  face B as on face A, so which face took which can be measured. */
const LOPSIDED: FilletProfile = {
  kind: 'shape',
  id: 'test:lopsided',
  name: 'Lopsided',
  shape: { b: 2, segs: [{ kind: 'line', to: [0, 2] }] },
}

const UNEVEN: Sized = { kind: 'chamfer', a: 0.001, b: 0.004, asymmetric: true }
const EVEN: Sized = { kind: 'chamfer', a: 0.001, b: 0.001, asymmetric: false }
const SHAPED: Sized = { kind: 'shape', width: 0.001 }
const ROUND: Sized = { kind: 'round', radius: 0.001 }

/** A ray from straight above (x, y) looking down. */
const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })
/** A ray from the front looking along +y at (x, z). */
const front = (x: number, z: number): Ray => ({ origin: [x, -10, z], direction: [0, 1, 0] })
const key = (k: string): KeyboardEvent => ({ key: k }) as KeyboardEvent

/** A w x d x h box with a corner at the origin. */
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

/** A circle of radius `r` about the origin, extruded `h`. */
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
  return scene.extrude_region(sketch, Array.from(scene.sketch_regions(sketch))[0], h)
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

function click(h: Harness, ray: Ray): void {
  h.tool.onPointerScreenMove(100, 100)
  h.tool.onPointerMove(null, ray)
  h.tool.onPointerDown(null, ray)
  h.tool.onPointerUp(null, ray)
}

function type(h: Harness, text: string): void {
  for (const c of text) h.tool.onKey(key(c))
}

const faceAt = (scene: Scene, ray: Ray): bigint => {
  const hit = scene.pick_face(...ray.origin, ...ray.direction)
  if (hit === undefined) throw new Error('no face there')
  return hit.face()
}

interface Asked {
  call: string
  primary: string | undefined
  kind: string
}

const ASKING = [
  'blend_preview',
  'blend_preview_typed',
  'blend_edges',
  'blend_edges_in_component',
  'max_blend_size',
  'pick_candidates',
] as const

/** Records every blend spec handed to the kernel from here on. */
function recordSpecs(scene: Scene): Asked[] {
  const asked: Asked[] = []
  for (const call of ASKING) {
    const real = (scene[call] as (...args: unknown[]) => unknown).bind(scene)
    vi.spyOn(scene, call).mockImplementation(((...args: unknown[]) => {
      for (const a of args) {
        if (typeof a !== 'string' || !a.startsWith('{')) continue
        const spec = JSON.parse(a) as { primary?: string; profile?: { kind: string } }
        if (spec.profile !== undefined) asked.push({ call, primary: spec.primary, kind: spec.profile.kind })
      }
      return real(...args)
    }) as never)
  }
  return asked
}

/** The distinct `primary` values among the specs of `kind`. */
const sides = (asked: Asked[], kind: string): Array<string | undefined> => [
  ...new Set(asked.filter((a) => a.kind === kind).map((a) => a.primary)),
]

/** The commit and the asks before it, which must exist. */
function expectAllAsk(asked: Asked[], kind: string, primary: string | undefined): void {
  const calls = new Set(asked.filter((a) => a.kind === kind).map((a) => a.call))
  expect(calls.has('blend_edges')).toBe(true)
  expect(calls.has('blend_preview') || calls.has('blend_preview_typed')).toBe(true)
  expect(sides(asked, kind)).toEqual([primary])
}

/** How much the blend of the top front edge of a box 0.5 tall takes off the
 *  top face and off the front face. */
function setbacks(scene: Scene, object: bigint): { top: number; front: number } {
  const mesh = scene.object_mesh(object)
  const p = Array.from(mesh.positions())
  mesh.free()
  let top = Number.POSITIVE_INFINITY
  let front = Number.NEGATIVE_INFINITY
  for (let i = 0; i < p.length; i += 3) {
    if (Math.abs(p[i + 2] - 0.5) < 1e-6) top = Math.min(top, p[i + 1])
    if (Math.abs(p[i + 1]) < 1e-6) front = Math.max(front, p[i + 2])
  }
  return { top, front: 0.5 - front }
}

/** Clicks the top front edge of a fresh box along `ray`, types `size` and
 *  Enter, and returns what was asked and the face the pointer was on. */
function commitTopFront(profile: FilletProfile, ray: Ray, size: string) {
  const h = setup()
  const box = makeBox(h.scene, 1, 1, 0.5)
  setFilletProfile(profile)
  const face = String(faceAt(h.scene, ray))
  const asked = recordSpecs(h.scene)
  click(h, ray)
  type(h, size)
  h.tool.onKey(key('Enter'))
  expect(h.hooks.onToast).not.toHaveBeenCalled()
  return { h, box, asked, face }
}

const ON_TOP = down(0.5, 0.004)
const ON_FRONT = front(0.5, 0.496)

describe('Fillet: a custom profile takes the face under the pointer', () => {
  it.each([
    ['top', ON_TOP],
    ['front', ON_FRONT],
  ])('names the %s face in every ask and in the commit', (_name, ray) => {
    const { asked, face } = commitTopFront(LOPSIDED, ray, '10')
    expectAllAsk(asked, 'custom', face)
  })

  it('cuts the first side into the face the pointer was on', () => {
    const onTop = commitTopFront(LOPSIDED, ON_TOP, '10')
    const a = setbacks(onTop.h.scene, onTop.box)
    expect(a.top).toBeCloseTo(0.01, 5)
    expect(a.front).toBeCloseTo(0.02, 5)
    const onFront = commitTopFront(LOPSIDED, ON_FRONT, '10')
    const b = setbacks(onFront.h.scene, onFront.box)
    expect(b.top).toBeCloseTo(0.02, 5)
    expect(b.front).toBeCloseTo(0.01, 5)
  })

  it('names the same face in every ask for a width too large to build', () => {
    const h = setup()
    makeBox(h.scene, 1, 1, 0.5)
    setFilletProfile(LOPSIDED)
    const face = String(faceAt(h.scene, ON_TOP))
    const asked = recordSpecs(h.scene)
    click(h, ON_TOP)
    type(h, '900')
    h.tool.onKey(key('Enter'))
    expect(asked.length).toBeGreaterThan(0)
    expect(sides(asked, 'custom')).toEqual([face])
  })

  it('names no face where none is under the pointer', () => {
    // Passing control: a custom profile sends no side here today either. Only
    // what is asked matters; the kernel refuses a box's corners for it.
    const h = setup()
    const box = makeBox(h.scene, 1, 1, 0.5)
    setFilletProfile(LOPSIDED)
    const asked = recordSpecs(h.scene)
    h.tool.setSelection([{ kind: 'object', id: box }])
    type(h, '10')
    h.tool.onKey(key('Enter'))
    expectAllAsk(asked, 'custom', undefined)
  })
})

describe('Fillet: an uneven chamfer', () => {
  it.each([
    ['top', ON_TOP],
    ['front', ON_FRONT],
  ])('names the %s face the pointer was on (control)', (_name, ray) => {
    const { asked, face } = commitTopFront({ kind: 'chamfer' }, ray, '10,30')
    const uneven = asked.filter((a) => a.call === 'blend_edges')
    expect(uneven.map((a) => a.primary)).toEqual([face])
    // The arming preview is an even chamfer, which names none.
    expect(sides(asked, 'chamfer').filter((s) => s !== undefined)).toEqual([face])
  })

  it('names no face where none is under the pointer', () => {
    const h = setup()
    const box = makeBox(h.scene, 1, 1, 0.5)
    setFilletProfile({ kind: 'chamfer' })
    const asked = recordSpecs(h.scene)
    h.tool.setSelection([{ kind: 'object', id: box }])
    type(h, '10,30')
    h.tool.onKey(key('Enter'))
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    expectAllAsk(asked, 'chamfer', undefined)
  })
})

describe('Fillet: the size limits beside an earlier round', () => {
  it('asks for the shorter chains with the face the commit names', () => {
    const h = setup()
    const box = makeBox(h.scene, 0.1, 0.06, 0.04)
    const edge = resolveHover(h.scene, down(0.05, 0.0002), { noPropagate: false, worldPerPixel: null })
    if (edge.kind !== 'edge') throw new Error(`the front edge: ${edge.kind}`)
    h.scene.blend_edges(
      box,
      JSON.stringify({
        edges: edge.chain.edges.map(String),
        profile: { kind: 'round', radius: 0.0005, segments: 6 },
        corners: 'default',
      }),
    )
    setFilletProfile(LOPSIDED)
    const neighbor = down(0.0002, 0.03)
    const face = String(faceAt(h.scene, neighbor))
    const asked = recordSpecs(h.scene)
    click(h, neighbor)
    type(h, '0.4')
    h.tool.onKey(key('Enter'))
    expect(asked.some((a) => a.call === 'pick_candidates')).toBe(true)
    expectAllAsk(asked, 'custom', face)
  })
})

/** A box, its top front edge, the faces on both sides of it, and a pick of
 *  that edge as one part of a smooth run, which is what the tool probes. */
function probeSetup() {
  const h = setup()
  const box = makeBox(h.scene, 1, 1, 0.5)
  const hover = resolveHover(h.scene, ON_TOP, { noPropagate: false, worldPerPixel: null })
  if (hover.kind !== 'edge') throw new Error(`the front edge: ${hover.kind}`)
  const pick = (hitFace: bigint | null): Pick => ({
    run: { edge: hover.edge, chain: readChain(h.scene.picked_edge(box, hover.edge, true)) },
    object: box,
    frame: hover.frame,
    chain: hover.chain,
    seeds: [hover.edge],
    exact: true,
    face: false,
    hitFace,
    point: hover.point,
  })
  return { h, box, pick, top: faceAt(h.scene, ON_TOP), frontFace: faceAt(h.scene, ON_FRONT), edge: hover.edge }
}

describe('Fillet: the buildability probe', () => {
  const cases: Array<[string, FilletProfile]> = [
    ['custom profile', LOPSIDED],
    ['chamfer', { kind: 'chamfer' }],
  ]

  it.each(cases)('asks about a %s with the face the pointer was on', (_name, profile) => {
    const { h, pick, frontFace } = probeSetup()
    const asked = recordSpecs(h.scene)
    new ChainPlans(h.scene, () => 'same').widenPicks([pick(frontFace)], profile)
    // The probe's chamfer is even (it has no typed pair), which names none.
    expect(asked.length).toBeGreaterThan(0)
    expect(asked.map((a) => a.primary)).toEqual(asked.map(() => (profile.kind === 'chamfer' ? undefined : String(frontFace))))
  })

  it.each(cases)('never asks about a %s with a face the pick does not have', (_name, profile) => {
    // Passing control for the chamfer and, today, for the custom profile.
    const { h, pick } = probeSetup()
    const asked = recordSpecs(h.scene)
    new ChainPlans(h.scene, () => 'same').widenPicks([pick(null)], profile)
    expect(asked.length).toBeGreaterThan(0)
    expect(asked.map((a) => a.primary)).toEqual(asked.map(() => undefined))
  })

  it('does not answer for one face from what it learned about the other', () => {
    const { h, pick, top, frontFace } = probeSetup()
    const asked = recordSpecs(h.scene)
    const plans = new ChainPlans(h.scene, () => 'same')
    plans.widenPicks([pick(top)], LOPSIDED)
    asked.length = 0
    plans.widenPicks([pick(frontFace)], LOPSIDED)
    expect(sides(asked, 'custom')).toEqual([String(frontFace)])
  })
})

describe('Fillet: the spec and the size-limit key name the same side', () => {
  const target = (primaryFace: bigint | null, faceA = 901n): SolidTarget =>
    ({
      edges: [1n],
      frame: { scale: 1 },
      primaryFace,
      anchor: { theta: Math.PI / 2, faceA },
    }) as unknown as SolidTarget

  const sent = (t: SolidTarget, sized: Sized, profile: FilletProfile): string | undefined =>
    (JSON.parse(specJson(t, sized, profile, 1, null)) as { primary?: string }).primary

  const sided: Array<[string, Sized, FilletProfile]> = [
    ['custom profile', SHAPED, LOPSIDED],
    ['uneven chamfer', UNEVEN, { kind: 'chamfer' }],
  ]

  it.each(sided)('%s: sends the picked face', (_name, sized, profile) => {
    expect(sent(target(7n), sized, profile)).toBe('7')
  })

  it.each(sided)('%s: sends no face without a picked one, and never the anchor face', (_name, sized, profile) => {
    expect(sent(target(null), sized, profile)).toBeUndefined()
  })

  it.each(sided)('%s: keys a limit by the picked face', (_name, sized, profile) => {
    const a = limitKey(target(7n), sized, profile)
    expect(limitKey(target(8n), sized, profile)).not.toBe(a)
    expect(limitKey(target(null), sized, profile)).not.toBe(a)
  })

  it.each(sided)('%s: keys a limit with no picked face alike whatever the anchor face', (_name, sized, profile) => {
    expect(limitKey(target(null, 901n), sized, profile)).toBe(limitKey(target(null, 902n), sized, profile))
  })

  it.each([
    ['even chamfer', EVEN, { kind: 'chamfer' } as FilletProfile],
    ['round', ROUND, { kind: 'round' } as FilletProfile],
  ])('%s: sends no face and keys a limit by none (control)', (_name, sized, profile) => {
    expect(sent(target(7n), sized, profile)).toBeUndefined()
    expect(limitKey(target(7n), sized, profile)).toBe(limitKey(target(8n), sized, profile))
  })
})

describe('Fillet: a custom profile too wide is made at the limit', () => {
  const MADE = /^Fits up to [\d.]+ mm here\. Made an? [\d.]+ mm profile\.$/

  const featureSizes = (scene: Scene, object: bigint): number[] =>
    (JSON.parse(scene.blend_features_json(object)) as Array<{ size: number }>).map((r) => r.size)

  /** The largest width the kernel takes for `edges` with the lopsided shape. */
  function limitOf(scene: Scene, object: bigint, edges: bigint[], primary: bigint | null): number {
    const target = { edges, frame: { scale: 1 }, primaryFace: primary, anchor: { theta: Math.PI / 2, faceA: 0n } }
    return scene.max_blend_size(object, specJson(target, { kind: 'shape', width: 0.9 }, LOPSIDED, 1, null))
  }

  it('on the narrow face the pointer was on, with a note and no toast', () => {
    const h = setup()
    // A 100 x 60 plate 5 mm thick: its front face takes far less than 9 mm.
    const plate = makeBox(h.scene, 0.1, 0.06, 0.005)
    setFilletProfile(LOPSIDED)
    const ray = front(0.05, 0.0048)
    const face = faceAt(h.scene, ray)
    const edge = resolveHover(h.scene, ray, { noPropagate: false, worldPerPixel: null })
    if (edge.kind !== 'edge') throw new Error(`the top front edge: ${edge.kind}`)
    // The spec names the face here whether or not `specJson` does yet.
    const limit = h.scene.max_blend_size(
      plate,
      JSON.stringify({
        edges: edge.chain.edges.map(String),
        profile: { kind: 'custom', shape: (LOPSIDED as { shape: unknown }).shape, width: 0.009, arc_segments: 4 },
        corners: 'default',
        primary: String(face),
      }),
    )
    expect(limit).toBeLessThan(0.009)
    click(h, ray)
    type(h, '9')
    h.tool.onKey(key('Enter'))
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    const made = featureSizes(h.scene, plate)
    expect(made).toHaveLength(1)
    expect(made[0]).toBeCloseTo(limit, 5)
    expect(h.tool.statusHint()).toMatch(MADE)
  })

  it('with no face under the pointer, with a note and no toast', () => {
    const h = setup()
    // A 5 mm disk: its two rims are all its sharp edges, with no corner
    // between edges, which a custom profile cannot blend on a box.
    const disk = makeCylinder(h.scene, 0.05, 0.005)
    const limit = limitOf(h.scene, disk, Array.from(h.scene.object_sharp_edges(disk)), null)
    expect(limit).toBeLessThan(0.02)
    setFilletProfile(LOPSIDED)
    h.tool.setSelection([{ kind: 'object', id: disk }])
    type(h, '20')
    h.tool.onKey(key('Enter'))
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    const made = featureSizes(h.scene, disk)
    expect(made.length).toBeGreaterThan(0)
    for (const size of made) expect(size).toBeCloseTo(limit, 5)
    expect(h.tool.statusHint()).toMatch(MADE)
  })

  it('still says why where no width fits (control)', () => {
    const h = setup()
    const box = makeBox(h.scene, 1, 1, 0.1)
    setFilletProfile(LOPSIDED)
    click(h, ON_TOP)
    const refuse = (): never => {
      throw new Error('ProfileTooWide: the profile needs 0.5; 0 is available')
    }
    vi.spyOn(h.scene, 'blend_preview').mockImplementation(refuse)
    vi.spyOn(h.scene, 'blend_preview_typed').mockImplementation(refuse)
    vi.spyOn(h.scene, 'blend_edges').mockImplementation(refuse)
    type(h, '500')
    h.tool.onKey(key('Enter'))
    expect(featureSizes(h.scene, box)).toHaveLength(0)
    expect(h.hooks.onToast).toHaveBeenCalledWith(expect.any(String), 'ProfileTooWide')
  })
})
