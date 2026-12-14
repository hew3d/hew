/**
 * Typed length under an axis lock in a parallel view (S37 oracle), through
 * the REAL snap service and the REAL compiled kernel.
 *
 * With the lock axis pointing straight at the camera (Top view + blue lock),
 * the cursor carries no information about displacement: the locked snap
 * collapses onto the anchor. A typed length must then take its direction
 * from the LOCKED AXIS (as MoveTool does), not from the cursor-to-anchor
 * vector. `_commitTyped` takes it from `directionBetween(anchor, cursor)`,
 * which is null there ("Move the cursor to point the line, then type the
 * length.") and nothing is drawn.
 *
 * Cases marked GUARD describe behavior that must not change; they pass
 * on the unfixed code. The un-marked cases fail until the fix lands.
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { SnapService } from '../viewport/snapService'
import type { ApertureBasis, Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Snap } from './types'
import { LineTool } from './LineTool'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
})

type V3 = [number, number, number]

const W = 800
const H = 600
const WORLD_PER_PIXEL = 0.01 // parallel view: 8 m x 6 m on screen
const BASIS: ApertureBasis = { kind: 'parallel', worldPerPixel: WORLD_PER_PIXEL }
const NO_DIRECTION = 'Move the cursor to point the line, then type the length.'

/** A parallel (orthographic) camera at `eye` looking at the origin. */
function parallelCamera(eye: V3, up: V3): THREE.OrthographicCamera {
  const cam = new THREE.OrthographicCamera(-W / 2 * WORLD_PER_PIXEL, W / 2 * WORLD_PER_PIXEL, H / 2 * WORLD_PER_PIXEL, -H / 2 * WORLD_PER_PIXEL, 0.1, 1000)
  cam.position.set(...eye)
  cam.up.set(...up)
  cam.lookAt(0, 0, 0)
  cam.updateMatrixWorld(true)
  cam.updateProjectionMatrix()
  return cam
}
/** Top view: looking down -Z, screen-up = +Y. */
const topCamera = () => parallelCamera([0, 0, 50], [0, 1, 0])
/** Looking down -Y (Front-ish from +Y): screen-right = -X, screen-up = +Z. */
const downYCamera = () => parallelCamera([0, 50, 0], [0, 0, 1])

/** The parallel cursor ray through screen pixel (px, py). */
function rayAtPixel(cam: THREE.OrthographicCamera, px: number, py: number): Ray {
  const ndc = new THREE.Vector3((px / W) * 2 - 1, 1 - (py / H) * 2, -1)
  const o = ndc.clone().unproject(cam)
  const d = new THREE.Vector3(0, 0, -1).transformDirection(cam.matrixWorld)
  return { origin: [o.x, o.y, o.z], direction: [d.x, d.y, d.z] }
}
const toPixel = (cam: THREE.Camera, p: V3): [number, number] => {
  const v = new THREE.Vector3(...p).project(cam)
  return [((v.x + 1) / 2) * W, ((1 - v.y) / 2) * H]
}

const key = (tool: LineTool, k: string) =>
  tool.onKey({ key: k, repeat: false, preventDefault: () => { /* no-op */ } } as unknown as KeyboardEvent)

interface Run {
  segs: number[][]
  toasts: string[]
}

/**
 * Real flow: hover + click the world origin, press `arrow` (if any), hover
 * the world point `cursor` (empty space), type `len`, Enter.
 */
function run(cam: THREE.OrthographicCamera, opts: { arrow?: string; cursor: V3; len: string }): Run {
  const scene = new Scene()
  const segs: number[][] = []
  const real = scene.draft_add_segment.bind(scene)
  vi.spyOn(scene, 'draft_add_segment').mockImplementation((d, ax, ay, az, bx, by, bz) => {
    segs.push([ax, ay, az, bx, by, bz])
    return real(d, ax, ay, az, bx, by, bz)
  })
  const toasts: string[] = []
  const tool = new LineTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), (m: string) => toasts.push(m), vi.fn(), vi.fn())
  const svc = new SnapService(scene as unknown as WasmScene)
  tool.updateCamera(cam)

  const hover = (w: V3): { snap: Snap | null; ray: Ray } => {
    const [px, py] = toPixel(cam, w)
    const ray = rayAtPixel(cam, px, py)
    const c = tool.snapConstraint(ray)
    const { snap } = svc.resolve(
      ray, H, BASIS, c?.anchor, c?.lockAxis, c?.lockDirection, c?.constraintPlane, c?.offPlanePoints,
      undefined, c?.facesOnly, false, c?.seeThroughPoints, c?.fallbackPlane,
    )
    tool.onPointerMove(snap, ray)
    return { snap, ray }
  }

  const first = hover([0, 0, 0])
  tool.onPointerDown(first.snap, first.ray)
  if (opts.arrow) key(tool, opts.arrow)
  hover(opts.cursor)
  hover(opts.cursor)
  for (const ch of opts.len) key(tool, ch)
  key(tool, 'Enter')
  scene.free()
  return { segs, toasts }
}

const noDirection = (r: Run) => r.toasts.filter((m) => m === NO_DIRECTION)

describe('LineTool typed length under an end-on axis lock (real kernel, parallel view)', () => {
  it('blue lock, Top view, cursor over empty space: 500 draws (0,0,0)->(0,0,500), no toast', () => {
    const r = run(topCamera(), { arrow: 'ArrowUp', cursor: [2, 1.5, 0], len: '500' })
    expect(r.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    expect(r.segs[0]).toEqual([0, 0, 0, 0, 0, 500])
  })

  it('blue lock, Top view, cursor back over the anchor: 500 draws (0,0,0)->(0,0,500)', () => {
    const r = run(topCamera(), { arrow: 'ArrowUp', cursor: [0, 0, 0], len: '500' })
    expect(r.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    expect(r.segs[0]).toEqual([0, 0, 0, 0, 0, 500])
  })

  it('blue lock, Top view: a negative length (-300) goes toward -Z', () => {
    const r = run(topCamera(), { arrow: 'ArrowUp', cursor: [2, 1.5, 0], len: '-300' })
    expect(r.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    expect(r.segs[0]).toEqual([0, 0, 0, 0, 0, -300])
  })

  it('red lock, view down -Y: the X axis is not end-on, 500 draws (0,0,0)->(500,0,0) (cursor side +X)', () => {
    // Screen-right is -X here, so the cursor at world x=+2 is the +X side.
    const r = run(downYCamera(), { arrow: 'ArrowRight', cursor: [2, 0, 1.5], len: '500' })
    expect(r.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    expect(r.segs[0]).toEqual([0, 0, 0, 500, 0, 0])
  })

  it('green lock, view down -Y (end-on): 500 draws along Y from the anchor, no toast', () => {
    const r = run(downYCamera(), { arrow: 'ArrowLeft', cursor: [2, 0, 1.5], len: '500' })
    expect(noDirection(r)).toEqual([])
    expect(r.segs).toHaveLength(1)
    expect(r.segs[0].slice(0, 3)).toEqual([0, 0, 0])
    expect(r.segs[0][3]).toBeCloseTo(0, 9)
    expect(Math.abs(r.segs[0][4])).toBeCloseTo(500, 6)
    expect(r.segs[0][5]).toBeCloseTo(0, 9)
  })
})

describe('LineTool typed length: guards that pass on the unfixed code', () => {
  it('GUARD non-end-on: Top view, red lock, cursor on the +X side: 500 runs along X from the anchor', () => {
    const r = run(topCamera(), { arrow: 'ArrowRight', cursor: [2, 1.5, 0], len: '500' })
    expect(r.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    expect(r.segs[0][0]).toBeCloseTo(0, 9)
    expect(r.segs[0][1]).toBeCloseTo(0, 9)
    expect(r.segs[0][2]).toBeCloseTo(0, 9)
    expect(r.segs[0][3]).toBeCloseTo(500, 6)
    expect(r.segs[0][4]).toBeCloseTo(0, 9)
    expect(r.segs[0][5]).toBeCloseTo(0, 9)
  })

  it('GUARD non-end-on: Top view, red lock, cursor on the -X side: 500 runs toward -X', () => {
    const r = run(topCamera(), { arrow: 'ArrowRight', cursor: [-2, 1.5, 0], len: '500' })
    expect(r.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    expect(r.segs[0][3]).toBeCloseTo(-500, 6)
    expect(r.segs[0][4]).toBeCloseTo(0, 9)
  })

  it('GUARD no lock, cursor over empty space: a typed length runs along the cursor direction', () => {
    const r = run(topCamera(), { cursor: [3, 4, 0], len: '10' })
    expect(r.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    expect(r.segs[0][3]).toBeCloseTo(6, 6)
    expect(r.segs[0][4]).toBeCloseTo(8, 6)
    expect(r.segs[0][5]).toBeCloseTo(0, 9)
  })

  it('GUARD no lock, cursor exactly on the anchor: draws nothing and says to move the cursor', () => {
    const r = run(topCamera(), { cursor: [0, 0, 0], len: '500' })
    expect(r.segs).toHaveLength(0)
    expect(r.toasts).toContain(NO_DIRECTION)
  })
})
