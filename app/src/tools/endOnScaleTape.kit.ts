/**
 * Shared rig for the Scale and Tape Measure end-on red-state oracle (S37,
 * second round). NOT a test file; it builds on endOnRed.kit.ts and adds what
 * those two tools need that the Line/Move rig lacks: any camera (parallel,
 * slightly tilted parallel, perspective) and the object fixture Scale's gizmo
 * measures.
 *
 * ASSUMED NEW TOOL API (the implementer adds it; the tests read it), the same
 * surface Line and Move got:
 *   - `tool.blockedReason(): string | null`  the reason while the red state is
 *     on, else null.
 *   - `tool.statusHint()` and `tool.hoverHint()` both contain that reason
 *     while it is on.
 *   - while it is on, something in the tool's preview group is drawn in
 *     `cueColors().blocked`.
 *
 * Config note for the implementer: like endOnRed.kit.ts this file is not a
 * test and imports no node modules, but it names views; if the app `tsc` or
 * oxlint objects, list it where endOnRed.kit.ts is listed.
 */

import * as THREE from 'three'
import { Scene } from '../wasm/pkg/wasm_api.js'
import { SnapService } from '../viewport/snapService'
import type { ApertureBasis, Ray } from '../viewport/math'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Snap, SnapConstraint } from './types'
import { H, W, type V3 } from './endOnRed.kit'

export { END_ON_REASON, initKernel, makeBox, hasColor, key, type V3 } from './endOnRed.kit'

export interface ConstraintTool {
  snapConstraint?: (ray: Ray) => SnapConstraint | null
}

export interface Rig {
  scene: Scene
  svc: SnapService
  cam: THREE.Camera
  preview: THREE.Group
  toasts: string[]
  resolveAt: (tool: ConstraintTool, w: V3) => { snap: Snap | null; ray: Ray }
  rayTo: (w: V3) => Ray
  free: () => void
}

const WORLD_PER_PIXEL = 0.01 // parallel view: 8 m x 6 m on screen

export type CamKind = 'parallel' | 'perspective'

/** A camera at `eye` looking at `target`. Parallel: 8 m x 6 m window. */
export function makeCamera(kind: CamKind, eye: V3, up: V3, target: V3 = [0, 0, 0]): THREE.Camera {
  let cam: THREE.Camera
  if (kind === 'parallel') {
    cam = new THREE.OrthographicCamera(
      (-W / 2) * WORLD_PER_PIXEL, (W / 2) * WORLD_PER_PIXEL, (H / 2) * WORLD_PER_PIXEL, (-H / 2) * WORLD_PER_PIXEL, 0.1, 1000,
    )
  } else {
    cam = new THREE.PerspectiveCamera(45, W / H, 0.1, 1000)
  }
  cam.position.set(...eye)
  cam.up.set(...up)
  cam.lookAt(...target)
  cam.updateMatrixWorld(true)
  if (cam instanceof THREE.OrthographicCamera || cam instanceof THREE.PerspectiveCamera) cam.updateProjectionMatrix()
  return cam
}

function basisOf(kind: CamKind): ApertureBasis {
  return kind === 'parallel' ? { kind: 'parallel', worldPerPixel: WORLD_PER_PIXEL } : { kind: 'perspective', fovYDeg: 45 }
}

export function toPixel(cam: THREE.Camera, p: V3): [number, number] {
  const v = new THREE.Vector3(...p).project(cam)
  return [((v.x + 1) / 2) * W, ((1 - v.y) / 2) * H]
}

function rayAtPixel(cam: THREE.Camera, kind: CamKind, px: number, py: number): Ray {
  const ndc = new THREE.Vector3((px / W) * 2 - 1, 1 - (py / H) * 2, -1)
  if (kind === 'parallel') {
    const o = ndc.clone().unproject(cam)
    const d = new THREE.Vector3(0, 0, -1).transformDirection(cam.matrixWorld)
    return { origin: [o.x, o.y, o.z], direction: [d.x, d.y, d.z] }
  }
  const far = new THREE.Vector3(ndc.x, ndc.y, 0.5).unproject(cam)
  const o = cam.position
  const d = far.sub(o).normalize()
  return { origin: [o.x, o.y, o.z], direction: [d.x, d.y, d.z] }
}

export function makeRig(kind: CamKind, cam: THREE.Camera): Rig {
  const scene = new Scene()
  const svc = new SnapService(scene as unknown as WasmScene)
  const basis = basisOf(kind)
  const rayTo = (w: V3): Ray => {
    const [px, py] = toPixel(cam, w)
    return rayAtPixel(cam, kind, px, py)
  }
  const rig: Rig = {
    scene, svc, cam, preview: new THREE.Group(), toasts: [], rayTo,
    resolveAt: (tool, w) => {
      const ray = rayTo(w)
      const c = tool.snapConstraint?.(ray) ?? null
      const { snap } = svc.resolve(
        ray, H, basis, c?.anchor, c?.lockAxis, c?.lockDirection, c?.constraintPlane, c?.offPlanePoints,
        undefined, c?.facesOnly, false, c?.seeThroughPoints, c?.fallbackPlane,
      )
      return { snap, ray }
    },
    free: () => scene.free(),
  }
  return rig
}

export interface TapeView {
  name: string
  kind: CamKind
  camera: () => THREE.Camera
  /** The arrow key that locks the axis that points at the camera. */
  endOnKey: 'ArrowUp' | 'ArrowRight' | 'ArrowLeft'
  axis: 0 | 1 | 2
  /** An arrow key whose axis lies in the screen plane. */
  sideKey: 'ArrowUp' | 'ArrowRight' | 'ArrowLeft'
  sideAxis: 0 | 1 | 2
  /** The first-click point: empty ground in the Top view, a point on box A's face the view sees (box A: x 0..1, y 0..1, z 0..0.5) in the side views, where the ground is edge-on and snaps nothing. */
  p0: V3
  /** A hover over empty space, off the lock line's pixel. */
  empty: V3
  /** An endpoint of the reference box (x 2..3, y 1..2, z 0..1) at another station along the end-on axis. */
  refPoint: V3
  refStation: number
}

/** Parallel views looking straight along each axis (the kit's views). */
export const TAPE_VIEWS: TapeView[] = [
  { name: 'Top view, blue lock', kind: 'parallel', camera: () => makeCamera('parallel', [0, 0, 50], [0, 1, 0]), endOnKey: 'ArrowUp', axis: 2, sideKey: 'ArrowRight', sideAxis: 0, p0: [-1, 0.6, 0], empty: [1.5, 1.8, 0], refPoint: [2, 1, 1], refStation: 1 },
  { name: 'Front view (down -Y), green lock', kind: 'parallel', camera: () => makeCamera('parallel', [0, 50, 0], [0, 0, 1]), endOnKey: 'ArrowLeft', axis: 1, sideKey: 'ArrowRight', sideAxis: 0, p0: [0.5, 1, 0.25], empty: [1.5, 0, 1.8], refPoint: [2, 2, 1], refStation: 2 },
  { name: 'Right view (down -X), red lock', kind: 'parallel', camera: () => makeCamera('parallel', [50, 0, 0], [0, 0, 1]), endOnKey: 'ArrowRight', axis: 0, sideKey: 'ArrowLeft', sideAxis: 1, p0: [1, 0.5, 0.25], empty: [0, 1.8, 1.5], refPoint: [3, 1, 1], refStation: 3 },
]
