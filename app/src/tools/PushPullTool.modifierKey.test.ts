/** The Push/Pull hints name the platform's own extrude-as-new key. */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { PushPullTool } from './PushPullTool'
import type { Scene as WasmScene } from '../wasm/loader'

vi.mock('../platform', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../platform')>()),
  DETACH_MODIFIER_LABEL: '⌘',
}))

function hints(): string[] {
  const tool = new PushPullTool({} as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn())
  const inside = tool as unknown as { stage: unknown }
  const dragging = {
    kind: 'dragging',
    target: { kind: 'region', sketchHandle: 1n, regionHandle: 1n, normal: [0, 0, 1] },
    anchor: [0, 0, 0],
    distance: 0,
  }
  const seen: string[] = []
  for (const on of [false, true]) {
    if (on) tool.toggleExtrudeAsNew()
    inside.stage = { kind: 'idle' }
    seen.push(tool.statusHint())
    inside.stage = dragging
    seen.push(tool.statusHint())
  }
  return seen
}

describe('PushPullTool hints on a Mac', () => {
  it('say ⌘, never Ctrl', () => {
    const [, dragOff, idleOn, dragOn] = hints()
    expect(dragOff).toContain('Tap ⌘ to extrude a new object')
    expect(idleOn).toContain('⌘ is on')
    expect(dragOn).toContain('Tap ⌘ to push/pull')
    expect(`${dragOff} ${idleOn} ${dragOn}`).not.toContain('Ctrl')
  })
})
