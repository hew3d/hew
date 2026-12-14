/**
 * Review round 2, D15: a second host disarm (Undo/Redo/delete) while the
 * ended buffer holds text clears the buffer, so box and buffer agree.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { ProtractorTool } from './ProtractorTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 0], direction: [0, 0, -1] }
const snap = (o: Partial<Snap> = {}): Snap => ({ x: 0, y: 0, z: 0, kind: 'ground', ...o })
const key = (k: string) => ({ key: k, repeat: false, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

function setup() {
  let gen = 7n
  const scene = {
    face_normal: vi.fn(() => { throw new Error('not a live world-object face') }),
    history_generation: vi.fn(() => gen),
    undo_depth: vi.fn(() => 0),
    scene_undo: vi.fn(() => { gen += 1n; return { free() { /* no-op */ } } }),
    scene_redo: vi.fn(() => { gen += 1n; return { free() { /* no-op */ } } }),
    add_guide_line: vi.fn(() => { gen += 1n }),
    axes: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])),
  }
  const onMeasurement = vi.fn()
  const tool = new ProtractorTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), onMeasurement)
  tool.onPointerDown(snap(), RAY)
  tool.onPointerDown(snap({ x: 1 }), RAY)
  for (const ch of '30') tool.onKey(key(ch))
  tool.onKey(key('Enter'))
  const last = (): string => String(onMeasurement.mock.calls.at(-1)?.[0] ?? '')
  return { tool, onMeasurement, last }
}

describe('ProtractorTool second disarm (review D15)', () => {
  it('the second forgetRecall with text in the ended buffer clears the buffer', () => {
    const s = setup()
    s.tool.forgetRecall() // the window ends
    s.tool.onKey(key('5'))
    expect(s.last()).toContain('5')
    s.tool.forgetRecall() // the second disarm hides the box ...
    expect(s.last()).toBe('')
    expect(s.tool.hasArmedGesture()).toBe(false)
    // ... so the next digit starts fresh instead of appending to hidden text.
    s.tool.onKey(key('3'))
    expect(s.last()).not.toContain('53')
  })
})
