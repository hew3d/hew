/**
 * Round-7 oracle for the touching-holes branch (review TH-r6 D5, D10, D16).
 * Tests only; written against 0af23523.
 *
 *  - D10: after a blocked double-click repeat the drag stays open at the
 *    repeat depth, so the measurement readout shows that depth, not blank.
 *  - D5: the blocked repeat returns true (the Viewport must not fall through
 *    to its enter-context gesture).
 *  - D16: the blocked repeat shows red (ghost) AND the reason (status line),
 *    not either one.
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
  'Pushing all the way through here would leave walls that touch along a single line, which a solid can’t have. Push less than the full thickness.'
const SQUARE = new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0])
const snapAt = (z: number): Snap => ({ x: 0, y: 0, z, kind: 'endpoint' })

const report = () => ({
  is_through: () => false, removed_blends: () => [], converted_blends: () => [],
  result_objects: () => new BigUint64Array([]), free: vi.fn(),
})

/** A 1-thick plate; a pocket of d leaves less. A push (or verdict) of at
 *  least what is left is the touching-holes refusal. */
function repeatFake() {
  let left = 1
  let gen = 1n
  const scene = {
    history_generation: vi.fn(() => gen),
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
    component_member_sketches: vi.fn(() => new BigUint64Array([])),
    extrude_face_as_new_object: vi.fn(() => 42n),
    push_pull_verdict: vi.fn((_o: bigint, _f: bigint, d: number) => {
      const blocked = d <= -left + 1e-12
      return {
        blocked: () => blocked, code: () => (blocked ? 'TouchingHolesThrough' : undefined),
        reason: () => (blocked ? REASON : undefined), same_from: () => left, free: vi.fn(),
      }
    }),
    push_pull: vi.fn((_o: bigint, _f: bigint, d: number) => {
      if (d <= -left + 1e-12) throw new Error('TouchingHolesThrough: pushing through would leave walls that touch')
      left += d
      gen += 1n
      return report()
    }),
    push_pull_in_component: vi.fn(() => report()),
    scene_undo: vi.fn(() => ({ free: vi.fn() })),
    scene_redo: vi.fn(() => ({ free: vi.fn() })),
  }
  const preview = new THREE.Group()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new PushPullTool(scene as unknown as WasmScene, preview, vi.fn(), onToast, onMeasurement, vi.fn())
  return { scene, tool, preview, onToast, onMeasurement }
}

const ghostColors = (preview: THREE.Group): number[] => {
  const colors: number[] = []
  preview.traverse((o) => {
    if ((o as THREE.Mesh).isMesh === true) colors.push(((o as THREE.Mesh).material as THREE.MeshBasicMaterial).color.getHex())
  })
  return colors
}
const isRed = (p: THREE.Group) => {
  const c = ghostColors(p)
  return c.length > 0 && c.every((x) => x === cueColors().blocked)
}

/** A pocket of 0.5 (leaves 0.5), then a double-click: the repeat is through. */
function blockedRepeat() {
  const s = repeatFake()
  s.tool.onPointerDown(snapAt(0), RAY)
  s.tool.onPointerMove(snapAt(-0.5), RAY)
  s.tool.onPointerDown(snapAt(-0.5), RAY)
  expect(s.scene.push_pull).toHaveBeenCalledTimes(1)
  s.tool.onPointerDown(snapAt(0), RAY) // first click of the double
  s.onMeasurement.mockClear()
  const handled = s.tool.onDoubleClick(snapAt(0), RAY)
  return { ...s, handled }
}

describe('r7 D10: a blocked repeat shows its depth in the measurement readout', () => {
  it('the last readout after a blocked double-click is the repeat depth, not blank', () => {
    const s = blockedRepeat()
    const calls = s.onMeasurement.mock.calls.map((c) => String(c[0]))
    expect(calls.length).toBeGreaterThan(0)
    const last = calls.at(-1)!
    expect(last).not.toBe('')
    expect(last).toMatch(/0[.,]5/)
  })
})

describe('r7 D5: a blocked repeat is handled', () => {
  it('onDoubleClick returns true (no fall-through to the enter-context gesture)', () => {
    expect(blockedRepeat().handled).toBe(true)
  })
})

describe('r7 D16: the blocked repeat is red AND carries the reason', () => {
  it('the status line is exactly the reason', () => {
    expect(blockedRepeat().tool.statusHint()).toBe(REASON)
  })
  it('the ghost is red', () => {
    expect(isRed(blockedRepeat().preview)).toBe(true)
  })
  it('nothing was pushed or toasted', () => {
    const s = blockedRepeat()
    expect(s.scene.push_pull).toHaveBeenCalledTimes(1)
    expect(s.onToast).not.toHaveBeenCalled()
  })
})
