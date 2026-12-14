/**
 * Shared rig for the end-on-lock red-state oracle (S37). Real compiled
 * kernel, real SnapService, orthographic camera, and the tool's own
 * `snapConstraint` feeding the resolve exactly as Viewport.tsx does.
 *
 * NOT a test file. The three per-tool files import it
 * (LineTool/MoveTool .endOnRed.wasm.test.ts).
 *
 * ASSUMED NEW TOOL API (the implementer adds it; the tests read it):
 *   - `tool.blockedReason(): string | null`  the reason while the end-on red
 *     state is on, else null. Optional member of the Tool interface.
 *   - `tool.statusHint()` and `tool.hoverHint()` both return that reason
 *     while it is on (a non-color cue).
 *   - while it is on, something in the tool's preview group is drawn in
 *     `cueColors().blocked` (the color cue).
 */

import { readFile } from 'node:fs/promises'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import { SnapService } from '../viewport/snapService'
import type { ApertureBasis, Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Snap, SnapConstraint } from './types'

const __dirname = fileURLToPath(new URL('.', import.meta.url))

export async function initKernel(): Promise<void> {
  const wasmBytes = await readFile(resolve(__dirname, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
}

export type V3 = [number, number, number]

/** The reason text, exactly (typographic apostrophe in "can’t"). */
export const END_ON_REASON =
  'The pointer can’t set a length along this lock from here. Type one, point at something to match it, or use Orbit to change the view.'

export const W = 800
export const H = 600
const WORLD_PER_PIXEL = 0.01 // parallel view: 8 m x 6 m on screen
const BASIS: ApertureBasis = { kind: 'parallel', worldPerPixel: WORLD_PER_PIXEL }

function parallelCamera(eye: V3, up: V3): THREE.OrthographicCamera {
  const cam = new THREE.OrthographicCamera(
    (-W / 2) * WORLD_PER_PIXEL, (W / 2) * WORLD_PER_PIXEL, (H / 2) * WORLD_PER_PIXEL, (-H / 2) * WORLD_PER_PIXEL, 0.1, 1000,
  )
  cam.position.set(...eye)
  cam.up.set(...up)
  cam.lookAt(0, 0, 0)
  cam.updateMatrixWorld(true)
  cam.updateProjectionMatrix()
  return cam
}

/** A view and the lock that points straight at its camera. */
export interface EndOnView {
  name: string
  camera: () => THREE.OrthographicCamera
  /** The arrow key that locks the end-on axis. */
  endOnKey: 'ArrowUp' | 'ArrowRight' | 'ArrowLeft'
  /** An arrow key whose axis lies in the screen plane (not end-on). */
  sideKey: 'ArrowUp' | 'ArrowRight' | 'ArrowLeft'
  /** World point of empty space (no geometry anywhere near it, at height 0 along the end-on axis). */
  empty: (a: V3) => V3
  /** Axis index (0 red, 1 green, 2 blue) of the end-on lock. */
  axis: 0 | 1 | 2
  /** Axis index of `sideKey`'s lock. */
  sideAxis: 0 | 1 | 2
  /** Over a face of the reference box (x 2..3, y 1..2, z 0..1) that sits at a DIFFERENT
   *  station along the end-on axis than the anchor at the origin: the hover point and
   *  the station (along the end-on axis) a click there must commit at. */
  refHover: V3
  refStation: number
  /** A corner (endpoint) of the reference box on that same station. Line's frozen plane filters
   *  FACE and EDGE candidates out in the side views, so Line's reference test uses this. */
  refPoint: V3
}

export const VIEWS: EndOnView[] = [
  // Top: looking down -Z, screen-up +Y. Blue (ArrowUp) is end-on.
  { name: 'Top view, blue lock', camera: () => parallelCamera([0, 0, 50], [0, 1, 0]), endOnKey: 'ArrowUp', sideKey: 'ArrowRight', empty: (a) => [a[0] + 2, a[1] + 1.5, a[2]], axis: 2, sideAxis: 0, refHover: [2.5, 1.5, 1], refStation: 1, refPoint: [2, 1, 1] },
  // Looking down -Y (a Front-style view): green (ArrowLeft) is end-on.
  { name: 'Front view (down -Y), green lock', camera: () => parallelCamera([0, 50, 0], [0, 0, 1]), endOnKey: 'ArrowLeft', sideKey: 'ArrowRight', empty: (a) => [a[0] + 2, a[1], a[2] + 1.5], axis: 1, sideAxis: 0, refHover: [2.5, 2, 0.5], refStation: 2, refPoint: [2, 2, 1] },
  // Looking down -X (a Right-style side view): red (ArrowRight) is end-on.
  { name: 'Right view (down -X), red lock', camera: () => parallelCamera([50, 0, 0], [0, 0, 1]), endOnKey: 'ArrowRight', sideKey: 'ArrowLeft', empty: (a) => [a[0], a[1] + 2, a[2] + 1.5], axis: 0, sideAxis: 1, refHover: [3, 1.5, 0.5], refStation: 3, refPoint: [3, 1, 1] },
]

export interface Rig {
  scene: Scene
  svc: SnapService
  cam: THREE.OrthographicCamera
  preview: THREE.Group
  toasts: string[]
  /** Resolve through the real SnapService with the tool's own constraint, as Viewport does. */
  resolveAt: (tool: ConstraintTool, w: V3) => { snap: Snap | null; ray: Ray }
  free: () => void
}

export interface ConstraintTool {
  snapConstraint?: (ray: Ray) => SnapConstraint | null
}

export function rayAtPixel(cam: THREE.OrthographicCamera, px: number, py: number): Ray {
  const ndc = new THREE.Vector3((px / W) * 2 - 1, 1 - (py / H) * 2, -1)
  const o = ndc.clone().unproject(cam)
  const d = new THREE.Vector3(0, 0, -1).transformDirection(cam.matrixWorld)
  return { origin: [o.x, o.y, o.z], direction: [d.x, d.y, d.z] }
}

export function toPixel(cam: THREE.Camera, p: V3): [number, number] {
  const v = new THREE.Vector3(...p).project(cam)
  return [((v.x + 1) / 2) * W, ((1 - v.y) / 2) * H]
}

export function makeRig(cam: THREE.OrthographicCamera): Rig {
  const scene = new Scene()
  const svc = new SnapService(scene as unknown as WasmScene)
  const toasts: string[] = []
  const rig: Rig = {
    scene, svc, cam, preview: new THREE.Group(), toasts,
    resolveAt: (tool, w) => {
      const [px, py] = toPixel(cam, w)
      const ray = rayAtPixel(cam, px, py)
      const c = tool.snapConstraint?.(ray) ?? null
      const { snap } = svc.resolve(
        ray, H, BASIS, c?.anchor, c?.lockAxis, c?.lockDirection, c?.constraintPlane, c?.offPlanePoints,
        undefined, c?.facesOnly, false, c?.seeThroughPoints, c?.fallbackPlane,
      )
      return { snap, ray }
    },
    free: () => scene.free(),
  }
  return rig
}

/** A [x0,x1]x[y0,y1] box on the ground, `h` tall. Returns the object id. */
export function makeBox(scene: Scene, x0: number, y0: number, x1: number, y1: number, h: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  const regions = Array.from(scene.sketch_regions(sketch))
  return scene.extrude_region(sketch, regions[0], h)
}

export const key = (tool: { onKey(ev: KeyboardEvent): void }, k: string): void =>
  tool.onKey({ key: k, repeat: false, preventDefault: () => { /* no-op */ } } as unknown as KeyboardEvent)

/** True iff something in `group` is drawn in `hex` (a material color). */
export function hasColor(group: THREE.Object3D, hex: number): boolean {
  let found = false
  group.traverse((o) => {
    const m = (o as THREE.Mesh).material as THREE.Material | THREE.Material[] | undefined
    for (const mat of Array.isArray(m) ? m : m ? [m] : []) {
      const c = (mat as THREE.MeshBasicMaterial).color
      if (c !== undefined && c.getHex() === hex) found = true
    }
  })
  return found
}

/** The world point on the end-on axis through `a` at `t` along it. */
export function along(a: V3, axis: 0 | 1 | 2, t: number): V3 {
  const p: V3 = [a[0], a[1], a[2]]
  p[axis] += t
  return p
}
