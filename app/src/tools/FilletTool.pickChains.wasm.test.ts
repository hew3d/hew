/**
 * The Fillet tool beside an earlier round, through the real compiled kernel
 * (a Preview build). The tangent chain from the clicked edge runs round the
 * flat end the earlier round left, and a larger ball cannot roll round that
 * bend, so the click offers the edge alone as well. Hover shows the whole
 * chain; once there is a size, the highlight, the preview and the commit take
 * the longest chain that reaches it, and a drag stops at the largest size of
 * the shortest.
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
import { resetFilletSettingsForTest, setFilletProfile } from './filletSettings'
import { arcSegments } from './arcMath'
import type { BlendPreviewer, BlendPreviewRequest, BlendPreviewResult } from './fillet/previewer'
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

/** The whole chain from the neighbor: the edge, the six chords of the
 *  earlier round's end and the upright edge under them. */
const WHOLE = 8
const ALONE = 1

/** A ray from straight above (x, y) looking down. */
const down = (x: number, y: number): Ray => ({ origin: [x, y, 10], direction: [0, 0, -1] })
const key = (k: string): KeyboardEvent => ({ key: k }) as KeyboardEvent

/** On the top face just inside the edge at x = 0, which runs along y. */
const NEIGHBOR = down(0.0002, 0.03)

/** A 100 x 60 x 40 mm box whose top front edge (along x, at y = 0) carries a
 *  0.5 mm round, and the tool on it. */
function setup(previewer?: BlendPreviewer) {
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
    JSON.stringify({
      edges: front.chain.edges.map(String),
      profile: { kind: 'round', radius: 0.0005, segments: 6 },
      corners: 'default',
    }),
  )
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
  const tool = new FilletTool(scene, group, hooks as unknown as FilletHooks, { schedule: (cb) => cb(), previewer })
  return { scene, tool, group, hooks, box }
}

type Harness = ReturnType<typeof setup>

/** How many line segments the highlight draws, and how low it reaches. */
function highlight(h: Harness): { segments: number; lowest: number } {
  const line = h.group.getObjectByName('FilletHighlight') as LineSegments2 | undefined
  if (line === undefined) return { segments: 0, lowest: Number.NaN }
  const start = line.geometry.getAttribute('instanceStart')
  const end = line.geometry.getAttribute('instanceEnd')
  let lowest = Number.POSITIVE_INFINITY
  for (let i = 0; i < start.count; i++) lowest = Math.min(lowest, start.getZ(i), end.getZ(i))
  return { segments: start.count, lowest }
}

function arm(h: Harness): void {
  h.tool.onPointerScreenMove(100, 100)
  h.tool.onPointerMove(null, NEIGHBOR)
  h.tool.onPointerDown(null, NEIGHBOR)
  h.tool.onPointerUp(null, NEIGHBOR)
}

/** A ray from above through the point `size` along the radius handle's axis. */
function handleRay(h: Harness, size: number): Ray {
  const f = h.tool.gizmoHandle()
  if (f === null) throw new Error('no radius handle')
  return down(f.base[0] + f.axis[0] * size, f.base[1] + f.axis[1] * size)
}

function pressHandle(h: Harness): void {
  const m = h.tool.gizmoMarker({ kind: 'radius' })
  if (m === null) throw new Error('no radius marker')
  const ray = down(m[0], m[1])
  h.tool.onPointerScreenMove(100, 100)
  h.tool.onPointerMove(null, ray)
  h.tool.onPointerDown(null, ray)
}

function moveHandle(h: Harness, size: number, screenX: number): void {
  h.tool.onPointerScreenMove(screenX, 100)
  h.tool.onPointerMove(null, handleRay(h, size))
}

function sizes(h: Harness): number[] {
  const rows = JSON.parse(h.scene.blend_features_json(h.box)) as Array<{ size: number; intact: boolean }>
  expect(rows.every((r) => r.intact)).toBe(true)
  return rows.map((r) => r.size).sort((a, b) => a - b)
}

describe('FilletTool beside an earlier round', () => {
  it('shows the whole tangent chain on hover, before there is a size', () => {
    const h = setup()
    h.tool.onPointerMove(null, NEIGHBOR)
    expect(highlight(h).segments).toBe(WHOLE)
    expect(highlight(h).lowest).toBeCloseTo(0, 6)
  })

  it('takes the edge alone for a typed 1 mm, and builds it', () => {
    const h = setup()
    arm(h)
    h.tool.onKey(key('1'))
    expect(highlight(h).segments).toBe(ALONE)
    expect(highlight(h).lowest).toBeCloseTo(0.04, 6)
    expect(h.group.getObjectByName('FilletPatch')).toBeDefined()
    const depth = h.scene.undo_depth()
    h.tool.onKey(key('Enter'))
    expect(h.scene.undo_depth()).toBe(depth + 1)
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    const got = sizes(h)
    expect(got).toHaveLength(2)
    expect(got[0]).toBeCloseTo(0.0005, 9)
    expect(got[1]).toBeCloseTo(0.001, 9)
  })

  it('takes the whole chain for a typed size it reaches', () => {
    const h = setup()
    arm(h)
    for (const k of ['0', '.', '4']) h.tool.onKey(key(k))
    expect(highlight(h).segments).toBe(WHOLE)
    h.tool.onKey(key('Enter'))
    const got = sizes(h)
    expect(got).toHaveLength(2)
    expect(got[0]).toBeCloseTo(0.0004, 9)
  })

  it('shrinks and regrows the highlight as a drag crosses the whole chain limit', () => {
    const h = setup()
    arm(h)
    pressHandle(h)
    moveHandle(h, 0.0004, 140)
    expect(highlight(h).segments).toBe(WHOLE)
    moveHandle(h, 0.002, 160)
    expect(highlight(h).segments).toBe(ALONE)
    expect(h.group.getObjectByName('FilletPatch')).toBeDefined()
    moveHandle(h, 0.0003, 130)
    expect(highlight(h).segments).toBe(WHOLE)
    moveHandle(h, 0.002, 160)
    h.tool.onPointerUp(null, handleRay(h, 0.002))
    h.tool.onKey(key('Enter'))
    const got = sizes(h)
    expect(got).toHaveLength(2)
    expect(got[1]).toBeCloseTo(0.002, 6)
  })

  it('stops a drag at the largest size the edge alone takes, not the whole chain', () => {
    const h = setup()
    arm(h)
    pressHandle(h)
    moveHandle(h, 0.1, 300)
    expect(highlight(h).segments).toBe(ALONE)
    h.tool.onPointerUp(null, handleRay(h, 0.1))
    h.tool.onKey(key('Enter'))
    const got = sizes(h)
    expect(got).toHaveLength(2)
    expect(got[1]).toBeGreaterThan(0.0399)
    expect(got[1]).toBeLessThanOrEqual(0.04)
  })
})

/** The `profile` of every preview asked, in order, from a previewer that
 *  refuses outright, with no clamp of its own, whatever `takes` does not. */
function refusingPreviewer(takes: (profile: AskedProfile) => boolean) {
  const asked: AskedProfile[] = []
  const previewer: BlendPreviewer = {
    request(req: BlendPreviewRequest): BlendPreviewResult {
      const profile = (JSON.parse(req.spec) as { profile: AskedProfile }).profile
      asked.push(profile)
      if (!takes(profile)) {
        return { kind: 'refused', message: 'UnsupportedVertex: no', code: 'UnsupportedVertex', elapsedMs: 0 }
      }
      return {
        kind: 'ok',
        positions: new Float32Array(),
        normals: new Float32Array(),
        indices: new Uint32Array(),
        rails: new Float32Array(),
        replacedFaces: [],
        clamped: false,
        maxSize: 0,
        limitedBy: '',
        threeWayCorners: 0,
        elapsedMs: 0,
      }
    },
    cancel() {},
    dispose() {},
  }
  return { previewer, asked }
}

interface AskedProfile {
  kind: string
  radius?: number
  segments?: number
  setback_a?: number
}

const sizeAsked = (p: AskedProfile): number => p.radius ?? p.setback_a ?? 0
/** Above the largest size the edge alone takes, and below the sizes typed. */
const PAST_CAP = 0.05

describe('the preview past the largest size the pick takes', () => {
  it('is tried again under another profile after one profile refused it there', () => {
    const p = refusingPreviewer((q) => q.kind === 'chamfer' && sizeAsked(q) < PAST_CAP)
    const h = setup(p.previewer)
    arm(h)
    for (const k of ['1', '0', '0']) h.tool.onKey(key(k))
    expect(p.asked.some((q) => q.kind === 'round' && sizeAsked(q) > 0.03 && sizeAsked(q) < PAST_CAP)).toBe(true)
    p.asked.length = 0
    setFilletProfile({ kind: 'chamfer' })
    expect(p.asked.map(sizeAsked).some((s) => s > 0.03 && s < PAST_CAP)).toBe(true)
  })

  it('is tried again at a size with another facet count', () => {
    let refusedSegments: number | undefined
    const p = refusingPreviewer((q) => sizeAsked(q) < PAST_CAP && q.segments !== refusedSegments)
    const h = setup(p.previewer)
    arm(h)
    for (const k of ['1', '0']) h.tool.onKey(key(k))
    // The facet count 100 mm previews with, which the shape at the limit
    // refuses.
    h.tool.onKey(key('0'))
    refusedSegments = p.asked[p.asked.length - 1].segments
    h.tool.onKey(key('Backspace'))
    h.tool.onKey(key('0'))
    p.asked.length = 0
    h.tool.onKey(key('0'))
    const held = p.asked.filter((q) => sizeAsked(q) < PAST_CAP)
    expect(held.length).toBeGreaterThan(0)
    expect(held[0].segments).not.toBe(refusedSegments)
  })
})

/** A 1000 x 600 x 400 mm box whose top front edge carries a round of
 *  `radius` with the facet count the tool gives that size, and the tool. */
function bigSetup(radius: number) {
  const h = setup()
  const sketch = h.scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [
    [2, 0],
    [3, 0],
    [3, 0.6],
    [2, 0.6],
  ]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    h.scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  const box = h.scene.extrude_region(sketch, Array.from(h.scene.sketch_regions(sketch))[0], 0.4)
  const front = resolveHover(h.scene, down(2.5, 0.001), { noPropagate: false, worldPerPixel: null })
  if (front.kind !== 'edge') throw new Error(`the front edge: ${front.kind}`)
  h.scene.blend_edges(
    box,
    JSON.stringify({
      edges: front.chain.edges.map(String),
      profile: { kind: 'round', radius, segments: arcSegments(radius, Math.PI / 2) },
      corners: 'default',
    }),
  )
  return { ...h, box }
}

describe('the size of an earlier round, where it has more facets than a small one', () => {
  it.each([
    [60, 9],
    [100, 10],
  ])('takes the longer chain for a typed %i mm beside a round of that radius', (mm, edges) => {
    const h = bigSetup(mm / 1000)
    const left = down(2.001, 0.3)
    h.tool.onPointerScreenMove(100, 100)
    h.tool.onPointerMove(null, left)
    h.tool.onPointerDown(null, left)
    h.tool.onPointerUp(null, left)
    for (const k of String(mm)) h.tool.onKey(key(k))
    expect(highlight(h).segments).toBe(edges)
    const blend = vi.spyOn(h.scene, 'blend_edges')
    h.tool.onKey(key('Enter'))
    expect(h.hooks.onToast).not.toHaveBeenCalled()
    expect((JSON.parse(blend.mock.calls[0][1]) as { edges: string[] }).edges).toHaveLength(edges)
    // The two rounds are one size, so the kernel may list them as one blend.
    for (const size of sizes(h)) expect(size).toBeCloseTo(mm / 1000, 9)
    expect(h.scene.object_solid(h.box)).toBe(true)
  })
})

describe('a drag held at the largest size whose commit is refused for another reason', () => {
  it('says that reason, not a limit the held size did not pass', () => {
    const h = setup()
    arm(h)
    pressHandle(h)
    moveHandle(h, 0.1, 300)
    h.tool.onPointerUp(null, handleRay(h, 0.1))
    vi.spyOn(h.scene, 'blend_edges').mockImplementation(() => {
      throw new Error('UnsupportedVertex: no')
    })
    h.tool.onKey(key('Enter'))
    expect(h.hooks.onToast).toHaveBeenCalledTimes(1)
    expect(h.hooks.onToast.mock.calls[0][1]).toBe('UnsupportedVertex')
    expect(String(h.hooks.onToast.mock.calls[0][0])).not.toMatch(/limited/)
  })
})
