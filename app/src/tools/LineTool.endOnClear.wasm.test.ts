/**
 * S37 r11 oracle (T7, Line): the end-on cue (reason, status hint, blocked X)
 * CLEARS when a typed length is refused by the kernel, as it does when the
 * typed length commits. This reverses the r10 oracle (D8, LineTool.commitRefused:
 * the cue stays after a refused commit); commitRefused now asserts the same.
 *
 * Refusal path: an injected kernel throw in draft_add_segment (the catch in
 * _commitPlaneSegment, and _appendFacePoint for the face-anchored describe at
 * the end). What the typed buffer does after the refusal is NOT asserted
 * (the tool's own handling stays as it is).
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import { LineTool } from './LineTool'
import { cueColors } from './FollowMeTool'
import { END_ON_REASON, VIEWS, hasColor, initKernel, key, makeBox, makeRig, type V3 } from './endOnRed.kit'

beforeAll(initKernel)

const ORIGIN: V3 = [0, 0, 0]

describe.each(VIEWS)('Line, the cue clears when a typed length is refused: $name', (view) => {
  const empty = view.empty(ORIGIN)

  function start(refuse: boolean) {
    const rig = makeRig(view.camera())
    const real = rig.scene.draft_add_segment.bind(rig.scene)
    let calls = 0
    vi.spyOn(rig.scene, 'draft_add_segment').mockImplementation((d, ax, ay, az, bx, by, bz) => {
      calls += 1
      if (refuse) throw new Error('{"code":"PointOffPlane"}')
      return real(d, ax, ay, az, bx, by, bz)
    })
    const tool = new LineTool(rig.scene as never, rig.preview, vi.fn(), (m: string) => rig.toasts.push(m), vi.fn(), vi.fn())
    tool.updateCamera(rig.cam)
    const hover = (w: V3): void => { const r = rig.resolveAt(tool, w); tool.onPointerMove(r.snap, r.ray) }
    const down = (w: V3): void => { const r = rig.resolveAt(tool, w); tool.onPointerDown(r.snap, r.ray) }
    hover(ORIGIN)
    down(ORIGIN)
    key(tool, view.endOnKey)
    hover(empty)
    hover(empty)
    expect(tool.blockedReason()).toBe(END_ON_REASON)
    return { rig, tool, calls: () => calls }
  }

  const cueGone = (tool: LineTool, preview: ReturnType<typeof start>['rig']['preview']): void => {
    expect(tool.blockedReason()).toBeNull()
    expect(tool.statusHint()).not.toContain(END_ON_REASON)
    expect(tool.hoverHint()).toBeNull()
    expect(hasColor(preview, cueColors().blocked)).toBe(false)
  }

  it('a kernel-refused NEGATIVE typed length clears the cue too', () => {
    const r = start(true)
    for (const ch of '-500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toHaveLength(1)
    cueGone(r.tool, r.rig.preview)
    r.rig.free()
  })

  it('GUARD a typed length that commits clears the cue', () => {
    const r = start(false)
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    cueGone(r.tool, r.rig.preview)
    r.rig.free()
  })

  it('GUARD a click on empty space with nothing typed still does nothing and keeps the cue', () => {
    const r = start(false)
    const depth = r.rig.scene.undo_depth()
    const { snap, ray } = r.rig.resolveAt(r.tool, empty)
    r.tool.onPointerDown(snap, ray)
    expect(r.calls()).toBe(0)
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth)
    expect(r.tool.blockedReason()).toBe(END_ON_REASON)
    r.rig.free()
  })
})

/**
 * Face-anchored twin (_appendFacePoint branch of _commitTyped): the chain is
 * anchored on the top face of a real box, viewed from the top, with the blue
 * lock end-on. Only the top view has the face facing the camera. A typed
 * length along the lock leaves the face plane, so the commit itself runs
 * through _leaveFaceForPlane; the cue clear under test is the one in the face
 * branch of _commitTyped.
 */
describe('Line, face-anchored: the cue clears after a typed length', () => {
  const view = VIEWS[0]
  const ANCHOR: V3 = [0.5, 0.5, 0.5]
  const empty = view.empty(ANCHOR)

  function start(refuse: boolean) {
    const rig = makeRig(view.camera())
    makeBox(rig.scene, 0, 0, 1, 1, 0.5)
    const real = rig.scene.draft_add_segment.bind(rig.scene)
    let calls = 0
    vi.spyOn(rig.scene, 'draft_add_segment').mockImplementation((d, ax, ay, az, bx, by, bz) => {
      calls += 1
      if (refuse) throw new Error('{"code":"PointOffPlane"}')
      return real(d, ax, ay, az, bx, by, bz)
    })
    const tool = new LineTool(rig.scene as never, rig.preview, vi.fn(), (m: string) => rig.toasts.push(m), vi.fn(), vi.fn())
    tool.updateCamera(rig.cam)
    const hover = (w: V3): void => { const r = rig.resolveAt(tool, w); tool.onPointerMove(r.snap, r.ray) }
    const down = (w: V3): void => { const r = rig.resolveAt(tool, w); tool.onPointerDown(r.snap, r.ray) }
    hover(ANCHOR)
    down(ANCHOR)
    key(tool, view.endOnKey)
    hover(empty)
    hover(empty)
    expect(tool.blockedReason()).toBe(END_ON_REASON)
    return { rig, tool, calls: () => calls }
  }

  it('a kernel-refused typed length toasts once and the cue is gone', () => {
    const r = start(true)
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.calls()).toBeGreaterThan(0)
    expect(r.rig.toasts).toHaveLength(1)
    expect(r.tool.blockedReason()).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(r.tool.hoverHint()).toBeNull()
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.rig.free()
  })

  it('GUARD a typed length that commits clears the cue', () => {
    const r = start(false)
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.calls()).toBeGreaterThan(0)
    expect(r.rig.toasts).toEqual([])
    expect(r.tool.blockedReason()).toBeNull()
    expect(r.tool.hoverHint()).toBeNull()
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.rig.free()
  })
})
