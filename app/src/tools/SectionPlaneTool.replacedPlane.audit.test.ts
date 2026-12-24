/**
 * The section plane can change under a live sweep or an open retype window
 * (a Scene tab, View > Section Cut). The tool must not then write its own
 * older plane over the new one.
 */
import { describe, expect, it, vi } from 'vitest'
import * as THREE from 'three'
import { SectionPlaneTool } from './SectionPlaneTool'
import { SectionManager, type SectionPlane } from '../viewport/sectionManager'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const DIR: [number, number, number] = [-Math.SQRT1_2, 0, -Math.SQRT1_2]
const rayThroughZ = (z: number): Ray => ({ origin: [3, 0, z], direction: DIR })
const key = (k: string) => ({ key: k, preventDefault: () => {} }) as unknown as KeyboardEvent
const SCENE_PLANE = { origin: [0, 0, 5] as [number, number, number], normal: [0, 0, 1] as [number, number, number], active: true }

function harness() {
  const manager = new SectionManager()
  manager.place([0, 0, 0], [0, 0, 1])
  const commit = vi.fn((p: SectionPlane) => { manager.setPlane(p) })
  const tool = new SectionPlaneTool(
    { face_plane: vi.fn() } as unknown as WasmScene,
    new THREE.Group(),
    () => manager.current,
    () => ({ halfU: 10, halfV: 10, offsetU: 0, offsetV: 0 }),
    vi.fn(),
    vi.fn(),
    commit,
    () => manager.toggleActive(), vi.fn(), vi.fn(), vi.fn(), vi.fn(),
  )
  const arm = () => {
    tool.onPointerDown(null, rayThroughZ(0))
    tool.onPointerMove(null, rayThroughZ(1))
  }
  return { manager, tool, commit, arm }
}

describe('Section Plane: a plane replaced during a live sweep', () => {
  it('a click after a Scene brought another plane does not overwrite it', () => {
    const { manager, tool, commit, arm } = harness()
    arm()
    manager.setPlane(SCENE_PLANE)
    tool.onPointerMove(null, rayThroughZ(1))
    tool.onPointerDown(null, rayThroughZ(1))
    expect(commit).not.toHaveBeenCalled()
    expect(manager.current!.origin[2]).toBeCloseTo(5, 9)
  })

  it('a typed distance after a Scene brought another plane does not overwrite it', () => {
    const { manager, tool, commit, arm } = harness()
    arm()
    manager.setPlane(SCENE_PLANE)
    tool.onKey(key('2'))
    tool.onKey(key('Enter'))
    expect(commit).not.toHaveBeenCalled()
    expect(manager.current!.origin[2]).toBeCloseTo(5, 9)
  })

  it('a sweep committed after Section Cut was turned off stays off', () => {
    const { manager, tool, arm } = harness()
    arm()
    manager.toggleActive()
    tool.onKey(key('2'))
    tool.onKey(key('Enter'))
    expect(manager.current!.origin[2]).toBeCloseTo(2, 9)
    expect(manager.current!.active).toBe(false)
  })
})

describe('Section Plane: a plane replaced during the retype window', () => {
  it('a retype does not overwrite a Scene plane that is also active', () => {
    const { manager, tool, commit, arm } = harness()
    arm()
    tool.onKey(key('1'))
    tool.onKey(key('Enter'))
    manager.setPlane(SCENE_PLANE)
    commit.mockClear()
    tool.onKey(key('3'))
    tool.onKey(key('Enter'))
    expect(commit).not.toHaveBeenCalled()
    expect(manager.current!.origin[2]).toBeCloseTo(5, 9)
  })
})
