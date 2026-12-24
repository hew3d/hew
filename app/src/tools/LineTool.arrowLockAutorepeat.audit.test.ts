/**
 * A held arrow key sends repeated keydowns, and each one toggles Line's axis
 * lock, so the lock left behind depends on how long the key was down.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { LineTool } from './LineTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { draftMock } from './draftMock'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const at = (x: number, y: number): Snap => ({ x, y, z: 0, kind: 'ground' })
const key = (k: string, repeat: boolean): KeyboardEvent =>
  ({ key: k, repeat, preventDefault: () => {} }) as unknown as KeyboardEvent

function makeTool() {
  const dm = draftMock()
  const scene = {
    axes: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])),
    history_generation: vi.fn(() => 1n),
    pick_face: vi.fn(() => undefined),
    pick_sketch: vi.fn(() => undefined),
    ...dm.members,
    clear_transient_segments: vi.fn(),
    add_transient_segment: vi.fn(),
  } as unknown as WasmScene
  const tool = new LineTool(scene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn())
  return { tool }
}

describe('LineTool, a held arrow key', () => {
  it.each([0, 1, 2, 3])('keeps the red lock through %i autorepeat keydowns', (repeats) => {
    const { tool } = makeTool()
    tool.onPointerDown(at(0, 0), RAY)
    tool.onKey(key('ArrowRight', false))
    for (let i = 0; i < repeats; i++) tool.onKey(key('ArrowRight', true))
    expect((tool as unknown as { lockAxis: number | null }).lockAxis).toBe(0)
  })
})
