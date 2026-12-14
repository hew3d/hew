/**
 * A blind push the kernel blocks as a sliver (`push_pull_verdict` answers
 * blocked, code `NonManifoldResult`, the sliver sentence): the ghost turns
 * the blocked color, the status line gives the sliver reason, and a click
 * commits nothing. A shallower or deeper depth the verdict allows is not
 * blocked.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { PushPullTool } from './PushPullTool'
import { cueColors } from './FollowMeTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const SLIVER =
  'Pushing this shape would leave a sliver joined to the solid only along its edges. Push the small shape next to it as well, or erase the line between them.'
const SQUARE = new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0])

const snap = (z: number, kind: Snap['kind'] = 'endpoint'): Snap => ({ x: 0, y: 0, z, kind })

function makeScene(): WasmScene {
  return {
    history_generation: vi.fn(() => 1n),
    pick_face: vi.fn(() => ({ object: () => 3n, face: () => 4n, depth: () => 1, instance: () => undefined, free: vi.fn() })),
    session_stack: vi.fn(() => []),
    pick_sketch_region: vi.fn(() => undefined),
    pick_sketch_region_in_instance: vi.fn(() => undefined),
    instance_pose: vi.fn(() => new Float64Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0])),
    node_parent: vi.fn(() => undefined),
    face_normal: vi.fn(() => new Float64Array([0, 0, 1])),
    face_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    region_boundary: vi.fn(() => new Float32Array([])),
    face_boundary: vi.fn(() => SQUARE),
    extrude_region: vi.fn(() => 55n),
    push_pull: vi.fn(() => ({
      is_through: () => false, removed_blends: () => [], converted_blends: () => [],
      result_objects: () => new BigUint64Array([]),
      free: vi.fn(),
    })),
    push_pull_in_component: vi.fn(),
    component_member_sketches: vi.fn(() => new BigUint64Array([])),
    extrude_face_as_new_object: vi.fn(() => 42n),
  } as unknown as WasmScene
}

/** Blocked as a sliver at every blind depth into the 1 m plate. */
const sliverVerdict = (d: number) =>
  d < 0 && d > -1
    ? { blocked: () => true, code: () => 'NonManifoldResult', reason: () => SLIVER, same_from: () => 1, free: vi.fn() }
    : { blocked: () => false, code: () => undefined, reason: () => undefined, same_from: () => 1, free: vi.fn() }

function setup() {
  const scene = makeScene()
  ;(scene as unknown as Record<string, unknown>).push_pull_verdict = vi.fn((_o: bigint, _f: bigint, d: number) => sliverVerdict(d))
  const preview = new THREE.Group()
  const onCommit = vi.fn()
  const tool = new PushPullTool(scene, preview, onCommit, vi.fn(), vi.fn(), vi.fn())
  return { scene, tool, preview, onCommit }
}

const colors = (preview: THREE.Group): number[] => {
  const out: number[] = []
  preview.traverse((o) => {
    if ((o as THREE.Mesh).isMesh === true) out.push(((o as THREE.Mesh).material as THREE.MeshBasicMaterial).color.getHex())
  })
  return out
}

describe('a blind push the kernel blocks as a sliver', () => {
  it('shows the sliver reason in red and the click commits nothing', () => {
    const s = setup()
    s.tool.onPointerDown(snap(0), RAY)
    s.tool.onPointerMove(snap(-0.5), RAY)
    expect(s.tool.statusHint()).toBe(SLIVER)
    const c = colors(s.preview)
    expect(c.length).toBeGreaterThan(0)
    expect(c.every((x) => x === cueColors().blocked)).toBe(true)
    s.tool.onPointerDown(snap(-0.5), RAY)
    expect(s.scene.push_pull).not.toHaveBeenCalled()
    expect(s.onCommit).not.toHaveBeenCalled()
  })

  it('a pull the verdict allows is not blocked', () => {
    const s = setup()
    s.tool.onPointerDown(snap(0), RAY)
    s.tool.onPointerMove(snap(0.5), RAY)
    expect(s.tool.statusHint()).not.toBe(SLIVER)
    expect(colors(s.preview).every((x) => x !== cueColors().blocked)).toBe(true)
  })

  const type = (t: PushPullTool, buf: string) => { for (const ch of buf) t.onKey({ key: ch } as KeyboardEvent) }
  const key = (t: PushPullTool, k: string) => t.onKey({ key: k } as KeyboardEvent)

  it('a typed size the verdict blocks is flagged before Enter, and Enter does nothing', () => {
    const s = setup()
    s.tool.onPointerDown(snap(0), RAY)
    s.tool.onPointerMove(snap(-0.2), RAY) // the drag heads into the plate
    type(s.tool, '0.5')
    expect(s.tool.statusHint()).toBe(SLIVER)
    expect(colors(s.preview).every((x) => x === cueColors().blocked)).toBe(true)
    key(s.tool, 'Enter')
    expect(s.scene.push_pull).not.toHaveBeenCalled()
    expect(s.onCommit).not.toHaveBeenCalled()
    expect(s.tool.statusHint()).toBe(SLIVER)
    expect(colors(s.preview).every((x) => x === cueColors().blocked)).toBe(true)
  })

  it('retyping a blocked size to an allowed one clears the red and Enter then commits', () => {
    const s = setup()
    s.tool.onPointerDown(snap(0), RAY)
    s.tool.onPointerMove(snap(-0.2), RAY)
    type(s.tool, '0.5')
    expect(s.tool.statusHint()).toBe(SLIVER)
    for (let k = 0; k < 3; k++) key(s.tool, 'Backspace')
    type(s.tool, '2') // beyond the plate: the mock verdict allows it
    expect(s.tool.statusHint()).not.toBe(SLIVER)
    expect(colors(s.preview).every((x) => x !== cueColors().blocked)).toBe(true)
    key(s.tool, 'Enter')
    expect(s.scene.push_pull).toHaveBeenCalledTimes(1)
  })
})
