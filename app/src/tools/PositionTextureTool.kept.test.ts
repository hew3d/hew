/**
 * PositionTextureTool: a typed entry keeps every character it is given, and text that
 * cannot be read commits nothing.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { PositionTextureTool } from './PositionTextureTool'
import type { Snap, Tool } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import {
  frameToArray,
  frameToLocal2D,
  frameAbsolute,
  frameBasis,
  local2ToWorld,
  type UvFrameComponents,
} from './uvFrameMath'
import { planarDefaultFrame } from '../test/defaultUvFrame'
import { applyAffine3x4, applyAffine3x4Linear, type V3 } from '../viewport/geoHelpers'

/** Minimal KeyboardEvent-shaped fake — onKey only reads `.key` and (for
 *  Tab) calls `.preventDefault()`. */
function keyEvent(key: string): KeyboardEvent {
  return { key, preventDefault: () => { /* no-op */ } } as unknown as KeyboardEvent
}

/** Applies a UvFrameComponents to a world point, mirroring the kernel's
 *  `UvFrame::apply` (`uv = s·p + u0, t·p + v0`). */
function applyFrame(f: UvFrameComponents, p: readonly [number, number, number]): [number, number] {
  return [
    f.sx * p[0] + f.sy * p[1] + f.sz * p[2] + f.u0,
    f.tx * p[0] + f.ty * p[1] + f.tz * p[2] + f.v0,
  ]
}

function makeSnap(): Snap {
  return { x: 0, y: 0, z: 0, kind: 'on-face' }
}

/** A discrete POINT snap (the kind a dragged pin must land on exactly). */
function pointSnapAt(x: number, y: number, z: number, kind = 'endpoint'): Snap {
  return { x, y, z, kind }
}

/** Ray straight down the +Z axis onto the ground-plane face at z=0 (the
 *  fixture face's plane), hitting world point (x, y, 0). */
function rayAt(x: number, y: number): Ray {
  return { origin: [x, y, 5], direction: [0, 0, -1] }
}

function makeFacePick(object: bigint, face: bigint, instance?: bigint) {
  return {
    object: () => object,
    face: () => face,
    depth: () => 1,
    instance: () => instance,
    free: vi.fn(),
  }
}

function makeFaceMaterial(face: bigint, objectDefault: bigint) {
  return {
    face: () => face,
    depth: () => 1,
    object_default: () => objectDefault,
    free: vi.fn(),
  }
}

const MATERIAL_SENTINEL = BigInt('18446744073709551615')

function makeMaterialInfo(hasTexture: boolean, worldW = 1, worldH = 1) {
  return {
    has_texture: () => hasTexture,
    world_w: () => worldW,
    world_h: () => worldH,
    free: vi.fn(),
  }
}

interface SceneOpts {
  facePick?: ReturnType<typeof makeFacePick> | undefined
  faceMaterial?: ReturnType<typeof makeFaceMaterial> | undefined
  materialInfo?: ReturnType<typeof makeMaterialInfo> | undefined
  /** `face_uv_frame` result: `undefined` (stale), `[]` (unset/planar
   *  default), or an 8-element array (explicit frame). */
  uvFrame?: number[] | undefined
  setFrameThrows?: string
  facePlane?: { anchor: readonly [number, number, number]; normal: readonly [number, number, number] }
  historyGeneration?: () => bigint
  instancePose?: number[]
  /** `instance_expanded_members`/`instance_expanded_inherited` of the
   *  picked placement; omitted, nothing inherited. */
  expanded?: { members: bigint[]; inherited: bigint[] }
}

const FACE_NORMAL: [number, number, number] = [0, 0, 1]
const FACE_ANCHOR: [number, number, number] = [0, 0, 0]

/** The tool as the Tool interface sees it (its optional hooks). */
const asTool = (t: PositionTextureTool): Tool => t

/** lost-actions D42: what the cursor shows after the session ended on a model change. */
const ENDED_HINT = 'Position Texture ended because the model changed. Click the face to start again.'

/** The session basis the tool uses — `frameBasis` of the default frame, the ABSOLUTE
 *  rotation reference (the axes an untextured face's default projection
 *  aligns to). For the fixture normal: u = (0,-1,0), v = (1,0,0). */
const TESS = frameBasis(planarDefaultFrame(FACE_NORMAL, 1, 1), FACE_NORMAL)

/** Decomposes a committed/previewed frame into the user-facing absolute
 *  quantities, exactly as the tool derives them. */
function absOf(frame: UvFrameComponents, worldW = 1, worldH = 1) {
  const local = frameToLocal2D(frame, FACE_ANCHOR, TESS.u, TESS.v)
  return frameAbsolute(local, worldW, worldH)!
}

function makeWasmScene(opts: SceneOpts = {}): WasmScene {
  return {
    pick_face: vi.fn(() => opts.facePick),
    face_material: vi.fn(() => opts.faceMaterial),
    material_info: vi.fn(() => opts.materialInfo),
    face_plane: vi.fn(() => {
      const { anchor, normal } = opts.facePlane ?? { anchor: FACE_ANCHOR, normal: FACE_NORMAL }
      return new Float64Array([...anchor, ...normal])
    }),
    face_uv_frame: vi.fn(() => (opts.uvFrame === undefined ? undefined : new Float64Array(opts.uvFrame))),
    face_default_uv_frame: vi.fn((_o: bigint, _f: bigint, w: number, h: number) =>
      new Float64Array(frameToArray(planarDefaultFrame((opts.facePlane?.normal ?? FACE_NORMAL) as [number, number, number], w, h)))),
    set_face_uv_frame: vi.fn(() => {
      if (opts.setFrameThrows !== undefined) throw new Error(opts.setFrameThrows)
    }),
    // Not used by the tile-corner tool; stubbed so the red-check against the
    // pre-rework implementation (which fetched the boundary for its
    // spawn-clamp) fails on BEHAVIOR, not on a missing mock.
    face_boundary: vi.fn(() => new Float32Array([])),
    history_generation: vi.fn(opts.historyGeneration ?? (() => 0n)),
    instance_pose: vi.fn(() => (opts.instancePose === undefined ? undefined : new Float64Array(opts.instancePose))),
    instance_expanded_members: vi.fn(() => BigUint64Array.from(opts.expanded?.members ?? [])),
    instance_expanded_inherited: vi.fn(() => BigUint64Array.from(opts.expanded?.inherited ?? [])),
  } as unknown as WasmScene
}

function makeTool(scene: WasmScene) {
  const gizmoGroup = new THREE.Group()
  const previewFaceUv = vi.fn()
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new PositionTextureTool(scene, gizmoGroup, previewFaceUv, onCommit, onToast, onMeasurement)
  return { tool, gizmoGroup, previewFaceUv, onCommit, onToast, onMeasurement }
}

/** A textured-face fixture: object 3, face 4, its own material 9 is
 *  textured with a 1x1m tile, no explicit UvFrame (planar default). */
function texturedFixtureScene(overrides: SceneOpts = {}): WasmScene {
  return makeWasmScene({
    facePick: makeFacePick(3n, 4n),
    faceMaterial: makeFaceMaterial(9n, MATERIAL_SENTINEL),
    materialInfo: makeMaterialInfo(true, 1, 1),
    uvFrame: [],
    ...overrides,
  })
}

/** The last frame previewed. */
function lastPreviewFrame(previewFaceUv: ReturnType<typeof vi.fn>): UvFrameComponents {
  return previewFaceUv.mock.calls[previewFaceUv.mock.calls.length - 1][2] as UvFrameComponents
}

/** The single committed frame. */
function committedFrame(scene: WasmScene): UvFrameComponents {
  const calls = (scene.set_face_uv_frame as ReturnType<typeof vi.fn>).mock.calls
  const arr = calls[calls.length - 1][2] as Float64Array
  return {
    sx: arr[0], sy: arr[1], sz: arr[2],
    tx: arr[3], ty: arr[4], tz: arr[5],
    u0: arr[6], v0: arr[7],
  }
}

/** The three pin meshes, in build order: [0]=red, [1]=green, [2]=blue. */
function gizmoMeshes(gizmoGroup: THREE.Group): THREE.Mesh[] {
  return gizmoGroup.children.filter((c): c is THREE.Mesh => c instanceof THREE.Mesh)
}

/** Enters a session with a plain click (press + sub-threshold release), so
 *  the session is open, idle, with the seed frame untouched. */
function enterIdle(tool: PositionTextureTool, x = 0, y = 0): void {
  tool.onPointerDown(makeSnap(), rayAt(x, y))
  tool.onPointerUp(makeSnap(), rayAt(x, y))
}

const UNREADABLE = ['1,000.5', '1.2.3']

const box = (onMeasurement: ReturnType<typeof vi.fn>) => onMeasurement.mock.calls.at(-1)![0] as string

describe.each(UNREADABLE)('PositionTextureTool, typed %s', (text) => {
  it('angle or scale entry: Enter applies nothing and keeps every character', () => {
    const scene = texturedFixtureScene()
    const { tool, previewFaceUv, onCommit, onMeasurement } = makeTool(scene)
    enterIdle(tool)
    previewFaceUv.mockClear()
    for (const k of text) tool.onKey(keyEvent(k))
    expect(box(onMeasurement)).toContain(text)
    tool.onKey(keyEvent('Enter'))
    tool.onKey(keyEvent('Enter'))
    expect(previewFaceUv).not.toHaveBeenCalled()
    expect(scene.set_face_uv_frame).not.toHaveBeenCalled()
    expect(onCommit).not.toHaveBeenCalled()
    tool.onKey(keyEvent('Backspace'))
    expect(box(onMeasurement)).toContain(text.slice(0, -1))
  })

  it('length entry on the red pin: Enter moves nothing and keeps every character', () => {
    const scene = texturedFixtureScene()
    const { tool, previewFaceUv, onMeasurement } = makeTool(scene)
    tool.onPointerDown(makeSnap(), rayAt(0, 0))
    tool.onPointerMove(makeSnap(), rayAt(2, 0))
    previewFaceUv.mockClear()
    for (const k of text) tool.onKey(keyEvent(k))
    expect(box(onMeasurement)).toContain(text)
    tool.onKey(keyEvent('Enter'))
    tool.onKey(keyEvent('Enter'))
    expect(previewFaceUv).not.toHaveBeenCalled()
    expect(scene.set_face_uv_frame).not.toHaveBeenCalled()
    tool.onKey(keyEvent('Backspace'))
    expect(box(onMeasurement)).toContain(text.slice(0, -1))
  })
})
