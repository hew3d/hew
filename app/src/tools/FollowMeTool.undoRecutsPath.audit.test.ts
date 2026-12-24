/**
 * An undo that only removes a corner lying on a straight side of the picked
 * face leaves the path where it was, so the pick stays.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { FollowMeTool } from './FollowMeTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0.5, 0.5, 5], direction: [0, 0, -1] }
const CUT = [0, 0, 0, 0.5, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0]
const PLAIN = [0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0]

function pickedAfterUndo(before: number[], after: number[]): boolean {
  let loop = before
  const scene = {
    pick_sketch_edge: vi.fn(() => undefined),
    pick_face: vi.fn(() => ({ object: () => 30n, face: () => 31n, depth: () => 1, instance: () => undefined, free: vi.fn() })),
    pick_sketch_region: vi.fn(() => undefined),
    face_boundary: vi.fn(() => new Float32Array(loop)),
    node_parent: vi.fn(() => undefined),
  }
  const tool = new FollowMeTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), [])
  tool.onPointerDown(null, RAY)
  expect(tool.capturingInput()).toBe(true)
  loop = after
  tool.onHistoryChanged()
  return tool.capturingInput()
}

describe('FollowMeTool: undo under a picked face path', () => {
  it('keeps the pick when only a collinear corner goes', () => {
    expect(pickedAfterUndo(CUT, PLAIN)).toBe(true)
  })

  it('ends the pick when the outline changes', () => {
    expect(pickedAfterUndo(PLAIN, [0, 0, 0, 2, 0, 0, 2, 1, 0, 0, 1, 0])).toBe(false)
    expect(pickedAfterUndo(PLAIN, [0, 0, 0, 1, 0, 0, 0, 1, 0])).toBe(false)
  })
})
