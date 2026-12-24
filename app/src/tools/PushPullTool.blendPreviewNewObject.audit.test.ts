/**
 * With extrude-as-new on, the push leaves the source solid untouched, yet
 * the words beside the cursor still announce that fillets will be removed.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { PushPullTool } from './PushPullTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const at = (z: number): Snap => ({ x: 0, y: 0, z, kind: 'endpoint' })

function makeTool() {
  const scene = {
    history_generation: vi.fn(() => 1n),
    pick_face: vi.fn(() => ({ object: () => 3n, face: () => 4n, depth: () => 1, instance: () => undefined, free: vi.fn() })),
    pick_sketch_region: vi.fn(() => undefined),
    session_stack: vi.fn(() => []),
    instance_pose: vi.fn(() => undefined),
    node_parent: vi.fn(() => undefined),
    face_normal: vi.fn(() => new Float64Array([0, 0, 1])),
    face_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    face_boundary: vi.fn(() => new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0])),
    push_pull_blend_preview: vi.fn(() => ({ removed_blends: () => [9], converted_blends: () => [], free: vi.fn() })),
    extrude_face_as_new_object: vi.fn(() => 42n),
    push_pull: vi.fn(),
  }
  const tool = new PushPullTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn())
  return { scene, tool }
}

describe('PushPullTool, fillet words in extrude-as-new mode', () => {
  it('GUARD an ordinary push of the fillet face announces the removal', () => {
    const { tool } = makeTool()
    tool.onPointerDown(at(0), RAY)
    tool.onPointerMove(at(1), RAY)
    expect(tool.hoverHint()).toContain('fillet')
  })

  it('says nothing about fillets when the push makes a new object', () => {
    const { scene, tool } = makeTool()
    tool.toggleExtrudeAsNew()
    tool.onPointerDown(at(0), RAY)
    tool.onPointerMove(at(1), RAY)
    const words = tool.hoverHint()
    tool.onPointerDown(at(1), RAY)
    expect(scene.extrude_face_as_new_object).toHaveBeenCalled()
    expect(scene.push_pull).not.toHaveBeenCalled()
    expect(words).toBeNull()
  })
})
