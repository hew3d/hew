/**
 * S37 r10 oracle (D8), reversed by r11 (T7): a typed commit that the plane
 * commit then REFUSES clears the end-on cue, as a committed one does.
 *
 * Reachability: with a nonzero typed length the entry gates in _commitTyped
 * (typed zero, no direction) have already passed, so the refusal that follows
 * comes from _commitPlaneSegment (its same-point gate, or the kernel refusing
 * the draft). Neither is reachable from a clean rig with ordinary geometry, so
 * the kernel refusal is injected: draft_add_segment throws a kernel error. That
 * is the same catch path a real PointOffPlane or similar refusal takes
 * (toast, return false, lock and chain stay). The face-mode twin
 * (_appendFacePoint) is covered in LineTool.endOnClear.
 *
 * Expected: the toast fires, nothing is placed, and the reason and the
 * blocked X are gone (the next pointer event judges the state again).
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import { LineTool } from './LineTool'
import { cueColors } from './FollowMeTool'
import { END_ON_REASON, VIEWS, hasColor, initKernel, key, makeRig, type V3 } from './endOnRed.kit'

beforeAll(initKernel)

const ORIGIN: V3 = [0, 0, 0]

describe.each(VIEWS)('Line, a typed commit that is refused clears the end-on cue: $name', (view) => {
  const empty = view.empty(ORIGIN)

  function start(refuse: boolean) {
    const rig = makeRig(view.camera())
    const real = rig.scene.draft_add_segment.bind(rig.scene)
    let calls = 0
    vi.spyOn(rig.scene, 'draft_add_segment').mockImplementation((d, ax, ay, az, bx, by, bz) => {
      calls += 1
      if (refuse && calls > 0) throw new Error('{"code":"PointOffPlane"}')
      return real(d, ax, ay, az, bx, by, bz)
    })
    const tool = new LineTool(rig.scene as never, rig.preview, vi.fn(), (m: string) => rig.toasts.push(m), vi.fn(), vi.fn())
    tool.updateCamera(rig.cam)
    const hover = (w: V3): void => { const r = rig.resolveAt(tool, w); tool.onPointerMove(r.snap, r.ray) }
    const down = (w: V3): void => { const r = rig.resolveAt(tool, w); tool.onPointerDown(r.snap, r.ray) }
    hover(ORIGIN)
    down(ORIGIN)
    key(tool, view.endOnKey)
    return { rig, tool, hover, calls: () => calls }
  }

  it('the refused typed length toasts, and the reason and the X clear', () => {
    const r = start(true)
    r.hover(empty)
    r.hover(empty)
    expect(r.tool.blockedReason()).toBe(END_ON_REASON)
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.calls()).toBeGreaterThan(0) // the commit was attempted
    expect(r.rig.toasts).toHaveLength(1)
    expect(r.tool.blockedReason()).toBeNull() // T7: a refused typed length clears the cue
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.rig.free()
  })

  it('GUARD a typed length that succeeds clears the cue and releases the lock', () => {
    const r = start(false)
    r.hover(empty)
    r.hover(empty)
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.rig.free()
  })
})
