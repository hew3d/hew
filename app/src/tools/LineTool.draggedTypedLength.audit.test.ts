/**
 * A length half typed after a dragged line is thrown away when the mouse
 * moves a few pixels: the resize window closes and ends the chain, clearing
 * the typed buffer without a word.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { LineTool } from './LineTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { draftMock } from './draftMock'
import { DragCommitGate } from '../viewport/dragCommit'

const rayThrough = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const ground = (x: number, y: number): Snap => ({ x, y, z: 0, kind: 'ground' })
const px = (x: number, y: number): [number, number] => [100 + x * 100, 100 + y * 100]

function makeScene(): WasmScene {
  const dm = draftMock()
  let gen = 1n
  const baseEnd = dm.members.draft_end as unknown as (d: bigint) => string
  return {
    ...dm.members,
    history_generation: vi.fn(() => gen),
    draft_end: vi.fn((d: bigint) => { const r = baseEnd(d); gen += 1n; return r }),
    scene_undo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    scene_redo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    pick_face: vi.fn(() => undefined),
    pick_sketch: vi.fn(() => undefined),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    node_parent: vi.fn(() => undefined),
    axes: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])),
    clear_transient_segments: vi.fn(),
    add_transient_segment: vi.fn(),
  } as unknown as WasmScene
}

function moveTo(gate: DragCommitGate, tool: LineTool, x: number, y: number): void {
  tool.onPointerMove(ground(x, y), rayThrough(x, y))
  const [sx, sy] = px(x, y)
  tool.onPointerScreenMove(sx, sy)
  gate.move(1, sx, sy)
}

describe('LineTool, a length typed after a dragged line', () => {
  it('keeps the digits already typed when the pointer moves a little', () => {
    const scene = makeScene()
    const measurement = vi.fn()
    const tool = new LineTool(scene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), measurement)
    const gate = new DragCommitGate()
    moveTo(gate, tool, 0, 0)
    gate.press(tool, 1, ...px(0, 0), () => tool.onPointerDown(ground(0, 0), rayThrough(0, 0)))
    moveTo(gate, tool, 1, 0)
    gate.release(tool, 1, ...px(1, 0), () => tool.onPointerDown(ground(1, 0), rayThrough(1, 0)))

    tool.onKey({ key: '2' } as KeyboardEvent)
    tool.onKey({ key: '5' } as KeyboardEvent)
    moveTo(gate, tool, 1.1, 0) // 10 px
    tool.onKey({ key: '0' } as KeyboardEvent)
    expect(String(measurement.mock.calls.at(-1)?.[0])).toContain('250')
  })
})
