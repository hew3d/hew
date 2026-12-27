/**
 * A second point resting on nothing that has an owner (a drawing axis here)
 * watches nothing: a write elsewhere leaves the measurement going.
 */
import { beforeAll, describe, expect, it } from 'vitest'
import { TapeMeasureTool } from './TapeMeasureTool'
import { TAPE_VIEWS, initKernel, makeBox, makeRig, type V3 } from './endOnScaleTape.kit'

beforeAll(initKernel)

describe('Tape Measure, the second point hovering a drawing axis', () => {
  it('a box added far away does not end the measurement', () => {
    const view = TAPE_VIEWS[0]
    const rig = makeRig(view.kind, view.camera())
    makeBox(rig.scene, 0, 0, 1, 1, 0.5)
    const tool = new TapeMeasureTool(rig.scene as never, rig.preview, () => {}, () => {}, () => {})
    const hover = (w: V3) => { const at = rig.resolveAt(tool, w); tool.onPointerMove(at.snap, at.ray); return at.snap }
    hover(view.p0)
    const first = rig.resolveAt(tool, view.p0)
    tool.onPointerDown(first.snap, first.ray)
    expect(hover([3, 0, 0])?.kind).toBe('on-axis')
    expect(tool.hasArmedGesture()).toBe(true)
    makeBox(rig.scene, -6, -6, 1, 1, 0.5)
    tool.onDocumentChanged()
    expect(tool.hasArmedGesture()).toBe(true)
    rig.free()
  })
})

describe('Tape Measure, the first point resting on the origin', () => {
  it('a box added far away does not end the measurement', () => {
    const view = TAPE_VIEWS[0]
    const rig = makeRig(view.kind, view.camera())
    makeBox(rig.scene, 2, -3, 3, -2, 0.5)
    const tool = new TapeMeasureTool(rig.scene as never, rig.preview, () => {}, () => {}, () => {})
    const first = rig.resolveAt(tool, [0, 0, 0])
    // The origin reads as a point on geometry, with no owner.
    expect(first.snap).toMatchObject({ kind: 'endpoint', x: 0, y: 0, z: 0 })
    expect(first.snap?.object ?? first.snap?.instance).toBeUndefined()
    tool.onPointerDown(first.snap, first.ray)
    const next = rig.resolveAt(tool, [3, 0, 0])
    tool.onPointerMove(next.snap, next.ray)
    expect(tool.hasArmedGesture()).toBe(true)
    makeBox(rig.scene, -3, -2.5, -2, -1.5, 0.5)
    tool.onDocumentChanged()
    expect(tool.hasArmedGesture()).toBe(true)
    rig.free()
  })
})
