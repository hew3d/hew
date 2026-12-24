// Walk must start each drag from the view as it is, keep a drag whose release
// never arrived, and remember only the height the walker actually changed.
import { describe, it, expect, vi } from 'vitest'
import { WalkTool, WALK_MOVE_M_PER_PIXEL } from './WalkTool'
import type { Ray } from '../viewport/math'
import { DEFAULT_EYE_HEIGHT_M, type V3 } from './cameraWalkMath'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }

/** A camera the tool can read back, as the Viewport's is. */
function makeTool() {
  const camera = { eye: [0, 0, DEFAULT_EYE_HEIGHT_M] as V3, forward: [1, 0, 0] as V3 }
  let eyeHeight = DEFAULT_EYE_HEIGHT_M
  const applyPose = vi.fn((eye: V3, forward: V3) => {
    camera.eye = eye
    camera.forward = forward
  })
  const setEyeHeight = vi.fn((h: number) => {
    eyeHeight = h
  })
  const tool = new WalkTool(
    () => camera.eye,
    () => camera.forward,
    () => eyeHeight,
    setEyeHeight,
    applyPose,
    () => {},
  )
  const drag = (dy: number, shift = false) => {
    tool.onPointerRawDown(100, 100)
    tool.onPointerRawMove(100, 100 + dy, 1, { shift })
  }
  return { tool, camera, setEyeHeight, drag, height: () => eyeHeight }
}

describe('Walk after the view changed by another route', () => {
  it('drags on from the new view', () => {
    const { tool, camera, drag } = makeTool()
    drag(-50)
    tool.onPointerUp(null, RAY)
    camera.eye = [20, 30, 10]
    camera.forward = [0, 1, 0]
    drag(-100)
    expect(camera.eye[0]).toBeCloseTo(20, 6)
    expect(camera.eye[1]).toBeCloseTo(30 + 100 * WALK_MOVE_M_PER_PIXEL, 6)
    expect(camera.eye[2]).toBeCloseTo(10, 6)
  })

  it('re-heights at the new position, not the old one', () => {
    const { tool, camera } = makeTool()
    camera.eye = [20, 30, 10]
    camera.forward = [0, 1, 0]
    tool.onKey({ key: '2' } as KeyboardEvent)
    tool.onKey({ key: 'Enter' } as KeyboardEvent)
    expect(camera.eye).toEqual([20, 30, 2])
  })
})

describe('Walk drag whose release never arrives', () => {
  const losses: [string, (t: WalkTool) => void][] = [
    ['a button-up move', (t) => t.onPointerRawMove(100, 0, 0, { shift: false })],
    ['a cancelled pointer', (t) => (t as unknown as { onPointerCancel?(): void }).onPointerCancel?.()],
    ['no event at all', () => {}],
  ]
  it.each(losses)('the next drag continues from there after %s', (_name, lose) => {
    const { tool, camera, drag } = makeTool()
    drag(-100)
    lose(tool)
    drag(-10)
    expect(camera.eye[0]).toBeCloseTo(110 * WALK_MOVE_M_PER_PIXEL, 6)
  })
})

describe('Walk and the session eye height', () => {
  it('a plain walk after flying up leaves the eye height alone', () => {
    const { tool, camera, drag, setEyeHeight } = makeTool()
    camera.eye = [0, 0, 8]
    tool.syncFromCamera()
    drag(-10)
    tool.onPointerUp(null, RAY)
    expect(setEyeHeight).not.toHaveBeenCalled()
  })

  it('a Shift drag after flying up changes it by the drag, not to the altitude', () => {
    const { tool, camera, drag, height } = makeTool()
    camera.eye = [0, 0, 8]
    tool.syncFromCamera()
    drag(-10, true)
    tool.onPointerUp(null, RAY)
    expect(height()).toBeCloseTo(DEFAULT_EYE_HEIGHT_M + 10 * WALK_MOVE_M_PER_PIXEL, 6)
  })

  it('a Shift drag to below the ground keeps a positive eye height', () => {
    const { tool, drag, height } = makeTool()
    drag(500, true)
    tool.onPointerUp(null, RAY)
    expect(height()).toBeGreaterThan(0)
  })
})
