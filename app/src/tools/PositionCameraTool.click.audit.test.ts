// Position Camera tells a click from a drag by how far the pointer moved on
// screen, and ends a press whose release never arrives.
import { describe, it, expect, vi } from 'vitest'
import { PositionCameraTool } from './PositionCameraTool'
import type { Snap } from './types'
import type { Ray } from '../viewport/math'
import { headingFromForward, type V3 } from './cameraWalkMath'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const at = (x: number, y: number): Snap => ({ x, y, z: 0, kind: 'ground' })

type Hooks = {
  onPointerRawDown?(x: number, y: number): void
  onPointerScreenMove?(x: number, y: number): void
  onPointerButtons?(buttons: number): void
  onPointerCancel?(): void
}

function makeTool() {
  const applyPose = vi.fn<(eye: V3, forward: V3) => void>()
  const onAutoSwitch = vi.fn()
  const tool = new PositionCameraTool(
    () => [0, 1, 0],
    () => 1.68,
    () => {},
    applyPose,
    onAutoSwitch,
    () => {},
  )
  const hooks = tool as unknown as Hooks
  const press = () => {
    tool.onPointerDown(at(0, 0), RAY)
    hooks.onPointerRawDown?.(100, 100)
  }
  const last = () => applyPose.mock.calls.at(-1)!
  return { tool, hooks, applyPose, onAutoSwitch, press, last }
}

function expectClickPose([eye, forward]: [V3, V3]) {
  expect(eye).toEqual([0, 0, 1.68])
  expect(forward[2]).toBeCloseTo(0, 6)
  expect(headingFromForward(forward)).toBeCloseTo(Math.PI / 2, 6)
}

describe('Position Camera click versus drag', () => {
  it('a release without pointer movement is a click, whatever it resolves to', () => {
    const { tool, press, last } = makeTool()
    press()
    tool.onPointerUp(at(30, 0), RAY)
    expectClickPose(last())
  })

  it('a few pixels of hand movement at site scale is still a click', () => {
    const { tool, hooks, press, last } = makeTool()
    press()
    hooks.onPointerScreenMove?.(102, 100)
    tool.onPointerUp(at(0.2, 0), RAY)
    expectClickPose(last())
  })

  it('a long movement on screen is a drag even over a short distance', () => {
    const { tool, hooks, press, last } = makeTool()
    press()
    hooks.onPointerScreenMove?.(160, 100)
    tool.onPointerUp(at(0.03, 0), RAY)
    expect(last()[1][2]).toBeLessThan(-0.9)
  })
})

describe('Position Camera press whose release never arrives', () => {
  it('stops following once the pointer is cancelled', () => {
    const { tool, hooks, press, applyPose } = makeTool()
    press()
    hooks.onPointerCancel?.()
    applyPose.mockClear()
    tool.onPointerMove(at(5, 0), RAY)
    expect(applyPose).not.toHaveBeenCalled()
  })

  it('stops following once the button is seen to be up', () => {
    const { tool, hooks, press, applyPose } = makeTool()
    press()
    applyPose.mockClear()
    hooks.onPointerButtons?.(0)
    tool.onPointerMove(at(5, 0), RAY)
    expect(applyPose).not.toHaveBeenCalled()
  })
})
