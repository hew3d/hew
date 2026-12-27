/**
 * The memo bound of the touching-holes verdict (`_throughMemo` in
 * PushPullTool.ts). The kernel's `push_pull_verdict(...).same_from()` names
 * the depth, in the object's own units and unsigned, from which on every
 * push of the same sign has the verdict just given. The tool remembers a
 * verdict only from that depth on, and reuses it only at or past it. These
 * specs give the mock a FINITE `same_from` (the existing suites never do, so
 * the finite arm of `_verdictAt` was unexercised) and pin the boundary:
 *
 *  - a depth just below the bound is asked again, on every move;
 *  - a depth at or above the bound is asked once per drag and sign, then reused;
 *  - a verdict from a blind depth is never reused for a deeper one, so a block
 *    past the bound is shown even after blind moves (a bound too small would
 *    miss the red cue);
 *  - nothing is reused across signs, and click and Enter always ask afresh.
 *
 * The mock is the kernel's answer for a 1 m plate pushed inward: blocked at
 * every depth of 1 m or more, `same_from` 1 for an inward push, 0 for a pull
 * (a pull sweeps nothing of the object beyond its end).
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { PushPullTool } from './PushPullTool'
import { cueColors } from './FollowMeTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const REASON =
  "Pushing all the way through here would leave walls that touch along a single line, which a solid can’t have. Push less than the full thickness."
const SQUARE = new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0])
const THICKNESS = 1

function makeSnap(overrides: Partial<Snap> = {}): Snap {
  return { x: 0, y: 0, z: 0, kind: 'ground', ...overrides }
}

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

/** The kernel's answer on a plate `THICKNESS` thick: blocked from the
 *  thickness inward on, with the reach it reports. */
const verdictFor = (d: number) => {
  const blocked = d <= -THICKNESS + 1e-12
  const reach = d < 0 ? THICKNESS : 0
  return {
    blocked: () => blocked,
    code: () => (blocked ? 'TouchingHolesThrough' : undefined),
    reason: () => (blocked ? REASON : undefined),
    same_from: () => reach,
    free: vi.fn(),
  }
}

function setup() {
  const scene = makeScene()
  const verdict = vi.fn((_o: bigint, _f: bigint, d: number) => verdictFor(d))
  ;(scene as unknown as Record<string, unknown>).push_pull_verdict = verdict
  const preview = new THREE.Group()
  const onCommit = vi.fn()
  const tool = new PushPullTool(scene, preview, onCommit, vi.fn(), vi.fn(), vi.fn())
  return { scene, verdict, tool, preview, onCommit }
}
type S = ReturnType<typeof setup>

const asked = (s: S): number[] => s.verdict.mock.calls.map((c) => c[2] as number)
const start = (t: PushPullTool) => t.onPointerDown(makeSnap({ kind: 'endpoint' }), RAY)
const move = (t: PushPullTool, z: number) => t.onPointerMove(makeSnap({ x: 0, y: 0, z, kind: 'endpoint' }), RAY)
const click = (t: PushPullTool, z: number) => t.onPointerDown(makeSnap({ x: 0, y: 0, z, kind: 'endpoint' }), RAY)
const isRed = (s: S) => {
  const colors: number[] = []
  s.preview.traverse((o) => {
    if ((o as THREE.Mesh).isMesh === true) colors.push(((o as THREE.Mesh).material as THREE.MeshBasicMaterial).color.getHex())
  })
  return colors.length > 0 && colors.every((x) => x === cueColors().blocked)
}

describe('the memo bound: same_from names where a verdict starts to hold for every deeper depth', () => {
  it('depths just below the bound are asked on every move, and show no block', () => {
    const s = setup()
    start(s.tool)
    const zs = [-0.9, -0.95, -0.99, -0.999]
    for (const z of zs) move(s.tool, z)
    expect(asked(s)).toHaveLength(zs.length)
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(isRed(s)).toBe(false)
  })

  it('depths at and past the bound are asked once, then reused, and stay red', () => {
    const s = setup()
    start(s.tool)
    for (const z of [-1, -1.2, -1.5, -3, -10]) move(s.tool, z)
    expect(asked(s)).toHaveLength(1)
    expect(asked(s)[0]).toBeCloseTo(-1, 6)
    expect(s.tool.statusHint()).toBe(REASON)
    expect(isRed(s)).toBe(true)
  })

  it('the boundary itself reuses: asked first past the bound, a move back to exactly the bound is not asked', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -1.2)
    move(s.tool, -1)
    expect(asked(s)).toHaveLength(1)
    expect(s.tool.statusHint()).toBe(REASON)
  })

  it('a block from past the bound is not reused below it: back at a blind depth it is asked again and clears', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -1.2)
    expect(isRed(s)).toBe(true)
    move(s.tool, -0.99)
    expect(asked(s)).toHaveLength(2)
    expect(asked(s)[1]).toBeCloseTo(-0.99, 6)
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(isRed(s)).toBe(false)
  })

  it('a clear verdict from a blind depth is never reused for a deeper one: the block past the bound is still shown', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -0.6)
    move(s.tool, -0.8)
    move(s.tool, -1.2)
    expect(asked(s)).toHaveLength(3)
    expect(asked(s)[2]).toBeCloseTo(-1.2, 6)
    expect(s.tool.statusHint()).toBe(REASON)
    expect(isRed(s)).toBe(true)
  })

  it('a pull is its own bucket: a remembered pull does not stand in for a push', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, 0.5)
    move(s.tool, 0.9)
    expect(asked(s)).toHaveLength(1) // reach 0: every pull has this verdict
    move(s.tool, -1.2)
    expect(asked(s).at(-1)).toBeCloseTo(-1.2, 6)
    expect(s.tool.statusHint()).toBe(REASON)
    expect(isRed(s)).toBe(true)
  })

  it('a click past the bound asks afresh even with the verdict remembered', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -1.2)
    move(s.tool, -2)
    expect(asked(s)).toHaveLength(1)
    click(s.tool, -2)
    expect(asked(s)).toHaveLength(2)
    expect(s.scene.push_pull).not.toHaveBeenCalled()
    expect(s.onCommit).not.toHaveBeenCalled()
  })
})

describe('an outside write during a drag drops the remembered verdict', () => {
  const unblocked = () => ({
    blocked: () => false,
    code: () => undefined,
    reason: () => undefined,
    same_from: () => THICKNESS as never,
    free: vi.fn(),
  })

  it('the ghost is judged afresh at once, and on the next move', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -1.2)
    expect(isRed(s)).toBe(true)
    s.verdict.mockImplementation(unblocked)
    s.tool.onDocumentChanged()
    expect(asked(s)).toHaveLength(2)
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(isRed(s)).toBe(false)
    move(s.tool, -2)
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(isRed(s)).toBe(false)
  })
})
