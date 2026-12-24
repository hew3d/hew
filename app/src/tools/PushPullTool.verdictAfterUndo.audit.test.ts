/**
 * The Push/Pull drag remembers the kernel's blocked verdict past a depth. An
 * undo mid-drag can change the solid so the same push passes, but the memo is
 * kept and the ghost and hint stay blocked. The verdict is mocked: what is
 * under test is when the tool asks again.
 */
import { describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { PushPullTool } from './PushPullTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const REASON = 'Pushing through here would leave walls that touch along a line.'
const SQUARE = new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0])
const at = (z: number): Snap => ({ x: 0, y: 0, z, kind: 'endpoint' })

describe('Push/Pull, the blocked verdict after an undo mid-drag', () => {
  it('asks again and clears the block once the undo made the push possible', () => {
    let blocked = true
    const scene = {
      history_generation: vi.fn(() => 1n),
      pick_face: vi.fn(() => ({ object: () => 3n, face: () => 4n, depth: () => 1, instance: () => undefined, free: vi.fn() })),
      session_stack: vi.fn(() => []),
      pick_sketch_region: vi.fn(() => undefined),
      pick_sketch_region_in_instance: vi.fn(() => undefined),
      node_parent: vi.fn(() => undefined),
      face_normal: vi.fn(() => new Float64Array([0, 0, 1])),
      face_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
      face_boundary: vi.fn(() => SQUARE),
      component_member_sketches: vi.fn(() => new BigUint64Array([])),
      push_pull_verdict: vi.fn((_o: bigint, _f: bigint, d: number) => {
        const no = blocked && d <= -1 + 1e-12
        return { blocked: () => no, code: () => (no ? 'TouchingHolesThrough' : undefined), reason: () => (no ? REASON : undefined), free: vi.fn() }
      }),
    } as unknown as WasmScene
    const tool = new PushPullTool(scene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn())
    tool.onPointerDown(at(0), RAY)
    tool.onPointerMove(at(-1.2), RAY)
    const shown = tool.statusHint()
    expect(shown).toContain('line')

    blocked = false // the undone step is what made the push impossible
    ;(tool as { onHistoryChanged?: () => void }).onHistoryChanged?.()
    tool.onPointerMove(at(-1.3), RAY)
    expect(tool.statusHint()).not.toBe(shown)
  })
})
