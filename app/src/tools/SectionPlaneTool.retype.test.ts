/**
 * Ruling 4, Section Plane: retyping a second offset REPLACES the first (the
 * section is one plane in the SectionManager, not a history entry). The tool's
 * commit callbacks are wired to a real SectionManager. Expected to PASS on the
 * base already: setPlane overwrites, and the retype re-applies from the base.
 */
import { describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { SectionPlaneTool } from './SectionPlaneTool'
import { SectionManager, type SectionPlane } from '../viewport/sectionManager'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const DIR: [number, number, number] = [-Math.SQRT1_2, 0, -Math.SQRT1_2]
const rayThroughZ = (z: number): Ray => ({ origin: [3, 0, z], direction: DIR })
const key = (k: string) => ({ key: k, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

describe('SectionPlaneTool retype REPLACES the section offset (ruling 4)', () => {
  it('1 Enter then 3 Enter leaves one active plane at 3 m', () => {
    const manager = new SectionManager()
    manager.place([0, 0, 0], [0, 0, 1])
    const setPlaneCalls: SectionPlane[] = []
    const tool = new SectionPlaneTool(
      { face_plane: vi.fn() } as unknown as WasmScene,
      new THREE.Group(),
      () => manager.current,
      () => ({ halfU: 10, halfV: 10, offsetU: 0, offsetV: 0 }),
      vi.fn(),
      vi.fn(),
      (p: SectionPlane) => { setPlaneCalls.push(p); manager.setPlane(p) },
      vi.fn(), vi.fn(), vi.fn(), vi.fn(), vi.fn(),
    )
    tool.onPointerDown(null, rayThroughZ(0))
    tool.onKey(key('1')); tool.onKey(key('Enter'))
    expect(manager.current!.origin[2]).toBeCloseTo(1, 9)
    tool.onKey(key('3')); tool.onKey(key('Enter'))
    expect(setPlaneCalls.length).toBeGreaterThanOrEqual(2)
    expect(manager.current).not.toBeNull()
    expect(manager.current!.active).toBe(true)
    expect(manager.current!.origin[2]).toBeCloseTo(3, 9)
  })
})
