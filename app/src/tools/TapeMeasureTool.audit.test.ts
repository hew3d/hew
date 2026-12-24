/**
 * Tape Measure audit oracles (area E), fake scene.
 */
import { describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { TapeMeasureTool } from './TapeMeasureTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const snap = (o: Partial<Snap>): Snap => ({ x: 0, y: 0, z: 0, kind: 'ground', ...o })
const key = (k: string) => ({ key: k, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent
const press = (tool: TapeMeasureTool, ...keys: string[]): void => { for (const k of keys) tool.onKey(key(k)) }

/** `red`/`green` are the drawing axes' X and Y directions. */
function rig(red: [number, number, number] = [1, 0, 0], green: [number, number, number] = [0, 1, 0]) {
  const points: number[][] = []
  const scene = {
    history_generation: vi.fn(() => 1n),
    add_guide_line: vi.fn(),
    add_guide_point: vi.fn((x: number, y: number, z: number) => { points.push([x, y, z]) }),
    pick_sketch: vi.fn(() => undefined),
    sketch_plane: vi.fn(() => undefined),
    pick_face: vi.fn(() => undefined),
    axes: vi.fn(() => new Float64Array([0, 0, 0, ...red, ...green, 0, 0, 1])),
  }
  const tool = new TapeMeasureTool(scene as unknown as WasmScene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn(), vi.fn(), false)
  return { tool, points }
}

function expectPoint(got: number[] | undefined, want: number[]): void {
  expect(got).toBeDefined()
  got!.forEach((v, i) => expect(v).toBeCloseTo(want[i], 9))
}

describe('Tape Measure typed distance direction', () => {
  // E24
  it('goes along the drawing red axis when the pointer has not moved', () => {
    const s = Math.SQRT1_2
    const { tool, points } = rig([s, s, 0], [-s, s, 0])
    tool.onPointerDown(snap({}), RAY)
    press(tool, '1', 'Enter')
    expectPoint(points[0], [s, s, 0])
  })
})
