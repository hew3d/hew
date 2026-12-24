// Look Around must pivot about where the camera is now, not where it was when
// the tool last moved it.
import { describe, it, expect, vi } from 'vitest'
import { LookAroundTool } from './LookAroundTool'
import { headingFromForward, type V3 } from './cameraWalkMath'

function makeTool() {
  const camera = { eye: [0, 0, 1.68] as V3, forward: [1, 0, 0] as V3 }
  const applyPose = vi.fn((eye: V3, forward: V3) => {
    camera.eye = eye
    camera.forward = forward
  })
  const tool = new LookAroundTool(
    () => camera.eye,
    () => camera.forward,
    () => 1.68,
    () => {},
    applyPose,
    () => {},
  )
  return { tool, camera }
}

describe('Look Around after the view changed by another route', () => {
  it('drags on from the new view', () => {
    const { tool, camera } = makeTool()
    camera.eye = [20, 30, 10]
    camera.forward = [0, 1, 0]
    tool.onPointerRawDown(100, 100)
    tool.onPointerRawMove(101, 100, 1, { shift: false })
    expect(camera.eye).toEqual([20, 30, 10])
    expect(headingFromForward(camera.forward)).toBeCloseTo(Math.PI / 2, 1)
  })

  it('re-heights at the new position, not the old one', () => {
    const { tool, camera } = makeTool()
    camera.eye = [20, 30, 10]
    tool.onKey({ key: '2' } as KeyboardEvent)
    tool.onKey({ key: 'Enter' } as KeyboardEvent)
    expect(camera.eye).toEqual([20, 30, 2])
  })
})
