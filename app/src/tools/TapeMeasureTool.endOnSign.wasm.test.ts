/**
 * S37 r11 oracle (M21, Tape Measure): a typed distance under the end-on red
 * state KEEPS ITS SIGN. Lock end-on, type -3, Enter: the point guide lands 3
 * along the lock axis on the NEGATIVE side of the first point; type 3: on the
 * positive side. The reading is the length (3 either way).
 *
 * Observed through the guide geometry (as TapeMeasureTool.endOnRed). Assumed
 * API: none new.
 */

import { beforeAll, describe, expect, it } from 'vitest'
import { TapeMeasureTool } from './TapeMeasureTool'
import { END_ON_REASON, TAPE_VIEWS, initKernel, key, makeBox, makeRig, type V3 } from './endOnScaleTape.kit'

beforeAll(initKernel)

describe.each(TAPE_VIEWS)('Tape Measure, typed sign under the end-on state: $name', (view) => {
  function typeAndEnter(text: string) {
    const rig = makeRig(view.kind, view.camera())
    makeBox(rig.scene, 0, 0, 1, 1, 0.5)
    const readouts: string[] = []
    const tool = new TapeMeasureTool(rig.scene as never, rig.preview, () => {}, (m: string) => rig.toasts.push(m), (m: string) => readouts.push(m))
    const hover = (w: V3): void => { const { snap, ray } = rig.resolveAt(tool, w); tool.onPointerMove(snap, ray) }
    const down = (w: V3): void => { const { snap, ray } = rig.resolveAt(tool, w); tool.onPointerDown(snap, ray) }
    hover(view.p0)
    down(view.p0)
    key(tool, view.endOnKey)
    hover(view.empty)
    hover(view.empty)
    expect(tool.blockedReason()).toBe(END_ON_REASON) // the state under test is on
    for (const ch of text) key(tool, ch)
    key(tool, 'Enter')
    const guides = Array.from(rig.scene.guide_ids()).map((id) => rig.scene.guide_geometry(id))
    expect(guides.every((g) => g !== undefined && g !== null)).toBe(true)
    const points = guides.map((g) => Array.from(g ?? []))
    const guideCount = rig.scene.guide_ids().length
    const toasts = rig.toasts
    rig.free()
    return { points, guideCount, toasts, readouts }
  }
  /** A guide point sits at p0 with the lock-axis coordinate moved by `delta`. */
  const has = (points: number[][], delta: number): boolean => points.some((g) => g.length === 3
    && [0, 1, 2].every((i) => Math.abs(g[i] - (view.p0[i] + (i === view.axis ? delta : 0))) < 1e-9))

  it('a NEGATIVE typed distance puts the guide point on the negative side of the lock axis', () => {
    const r = typeAndEnter('-3')
    expect(r.toasts).toEqual([])
    expect(r.guideCount).toBe(2)
    expect(has(r.points, -3)).toBe(true)
    expect(has(r.points, 3)).toBe(false)
  })

  it('GUARD a positive typed distance puts the guide point on the positive side of the lock axis', () => {
    const r = typeAndEnter('3')
    expect(r.toasts).toEqual([])
    expect(r.guideCount).toBe(2)
    expect(has(r.points, 3)).toBe(true)
    expect(has(r.points, -3)).toBe(false)
  })
})
