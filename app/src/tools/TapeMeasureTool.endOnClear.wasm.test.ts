/**
 * S37 r11 oracle (T7, Tape Measure): the end-on cue clears when a typed
 * distance's guide creation is refused by the kernel, and when it commits.
 * Tape resets to idle in _commitMeasure whatever the guide calls do, so these
 * are expected GREEN today (controls). Refusal path: an injected throw in
 * add_guide_point (the catch toasts "Couldn't create guide"). The typed
 * buffer is not asserted.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import { TapeMeasureTool } from './TapeMeasureTool'
import { cueColors } from './FollowMeTool'
import { END_ON_REASON, TAPE_VIEWS, hasColor, initKernel, key, makeBox, makeRig, type V3 } from './endOnScaleTape.kit'

beforeAll(initKernel)

describe.each(TAPE_VIEWS)('Tape Measure, the cue clears when a typed distance is refused: $name', (view) => {
  function start(refuse: boolean) {
    const rig = makeRig(view.kind, view.camera())
    makeBox(rig.scene, 0, 0, 1, 1, 0.5)
    let calls = 0
    const real = rig.scene.add_guide_point.bind(rig.scene)
    vi.spyOn(rig.scene, 'add_guide_point').mockImplementation((...args: unknown[]) => {
      calls += 1
      if (refuse) throw new Error('{"code":"Unknown"}')
      return (real as (...a: unknown[]) => unknown)(...args) as never
    })
    const tool = new TapeMeasureTool(rig.scene as never, rig.preview, () => {}, (m: string) => rig.toasts.push(m), () => {})
    const hover = (w: V3): void => { const { snap, ray } = rig.resolveAt(tool, w); tool.onPointerMove(snap, ray) }
    const down = (w: V3): void => { const { snap, ray } = rig.resolveAt(tool, w); tool.onPointerDown(snap, ray) }
    hover(view.p0)
    down(view.p0)
    key(tool, view.endOnKey)
    hover(view.empty)
    hover(view.empty)
    expect(tool.blockedReason()).toBe(END_ON_REASON)
    return { rig, tool, calls: () => calls }
  }

  const cueGone = (tool: TapeMeasureTool, preview: ReturnType<typeof start>['rig']['preview']): void => {
    expect(tool.blockedReason()).toBeNull()
    expect(tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(preview, cueColors().blocked)).toBe(false)
  }

  it('GUARD a refused typed distance: toast, and the cue is gone', () => {
    const r = start(true)
    key(r.tool, '5')
    key(r.tool, 'Enter')
    expect(r.calls()).toBeGreaterThan(0)
    expect(r.rig.toasts).toHaveLength(1)
    cueGone(r.tool, r.rig.preview)
    r.rig.free()
  })

  it('GUARD a typed distance that commits: the cue is gone', () => {
    const r = start(false)
    key(r.tool, '5')
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    cueGone(r.tool, r.rig.preview)
    r.rig.free()
  })
})
