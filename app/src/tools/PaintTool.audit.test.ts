/**
 * Reproducing tests for Paint defects with a fake scene.
 */
import { describe, it, expect, vi } from 'vitest'
import { PaintTool } from './PaintTool'
import type { Tool } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }

function hoveringLocked() {
  const state = { locked: true }
  const scene = {
    pick_face: () => ({ object: () => 3n, face: () => 4n, depth: () => 1, instance: () => undefined, free: vi.fn() }),
    node_frozen: () => (state.locked ? { kind: 'object', id: 3n } : undefined),
    node_locked: () => state.locked,
    node_parent: () => undefined,
    owner_definition: () => undefined,
    instances_of: () => [],
    definition_usage: () => 1,
  }
  const tool = new PaintTool(scene as unknown as WasmScene, vi.fn(), vi.fn(), vi.fn(), vi.fn())
  tool.onPointerMove(null, RAY)
  expect(tool.hoverHint()).not.toBeNull()
  return { tool, state }
}

describe('PaintTool audit', () => {
  // D24
  it('Escape clears the locked line beside the cursor', () => {
    const { tool } = hoveringLocked()
    tool.onKey({ key: 'Escape' } as KeyboardEvent)
    expect(tool.hoverHint()).toBeNull()
  })

  // D24
  it('undoing the lock clears the locked line beside the cursor', () => {
    const { tool, state } = hoveringLocked()
    state.locked = false
    ;(tool as Tool).onHistoryChanged?.()
    expect(tool.hoverHint()).toBeNull()
  })
})
