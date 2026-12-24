/**
 * A Shift-held lock must take the drawing axis the rubber band is closest
 * to. It picks by world components, then reads the index in the drawing
 * frame, so with rotated axes it locks the perpendicular axis.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { LineTool } from './LineTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { draftMock } from './draftMock'

const rayThrough = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const ground = (x: number, y: number): Snap => ({ x, y, z: 0, kind: 'ground' })

/** Drawing axes turned 90 degrees about blue: red = world +Y, green = world -X. */
function makeTool() {
  const dm = draftMock()
  const scene = {
    ...dm.members,
    history_generation: vi.fn(() => 1n),
    pick_face: vi.fn(() => undefined),
    pick_sketch: vi.fn(() => undefined),
    axes: vi.fn(() => new Float64Array([0, 0, 0, 0, 1, 0, -1, 0, 0, 0, 0, 1])),
    clear_transient_segments: vi.fn(),
    add_transient_segment: vi.fn(),
  } as unknown as WasmScene
  const tool = new LineTool(scene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn())
  return { tool, log: dm.log }
}

function aimAlongRed() {
  const made = makeTool()
  made.tool.onPointerDown(ground(0, 0), rayThrough(0, 0))
  made.tool.onPointerMove(ground(0.05, 1), rayThrough(0.05, 1))
  made.tool.setShiftHeld(true)
  return made
}

describe('LineTool: Shift lock with rotated drawing axes', () => {
  it('locks the drawing axis the segment is closest to', () => {
    const { tool } = aimAlongRed()
    expect((tool as unknown as { lockAxis: unknown }).lockAxis).toBe(0)
  })

  it('runs a typed length along the axis being aimed at', () => {
    const { tool, log } = aimAlongRed()
    for (const c of '2m') tool.onKey({ key: c } as KeyboardEvent)
    tool.onKey({ key: 'Enter' } as KeyboardEvent)
    expect(log.segments).toHaveLength(1)
    expect(log.segments[0][3]).toBeCloseTo(0, 9)
    expect(log.segments[0][4]).toBeCloseTo(2, 9)
  })
})
