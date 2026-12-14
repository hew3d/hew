/**
 * S37 r11 oracle (T7, Move): the end-on cue clears when a typed distance is
 * refused by the kernel, and when it commits. Move ends its gesture before it
 * commits, so these are expected GREEN today (controls that pin the rule for
 * the lead's fix). Refusal path: an injected throw in transform_selection.
 * The typed buffer is not asserted.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import { MoveTool } from './MoveTool'
import { cueColors } from './FollowMeTool'
import { END_ON_REASON, VIEWS, hasColor, initKernel, key, makeBox, makeRig, type EndOnView, type V3 } from './endOnRed.kit'

beforeAll(initKernel)

const BASE: Record<EndOnView['axis'], V3> = { 2: [0.5, 0.5, 0.5], 1: [0.5, 1, 0.25], 0: [1, 0.5, 0.25] }

describe.each(VIEWS)('Move, the cue clears when a typed distance is refused: $name', (view) => {
  function start(refuse: boolean) {
    const rig = makeRig(view.camera())
    const a = makeBox(rig.scene, 0, 0, 1, 1, 0.5)
    let calls = 0
    const real = rig.scene.transform_selection.bind(rig.scene)
    vi.spyOn(rig.scene, 'transform_selection').mockImplementation((...args: unknown[]) => {
      calls += 1
      if (refuse) throw new Error('{"code":"Unknown"}')
      return (real as (...a: unknown[]) => unknown)(...args) as never
    })
    const tool = new MoveTool(rig.scene as never, rig.preview, null, [{ kind: 'object', id: a }], vi.fn(), (m: string) => rig.toasts.push(m))
    const base = BASE[view.axis]
    const hover = (w: V3): void => { const { snap, ray } = rig.resolveAt(tool, w); tool.onPointerMove(snap, ray) }
    const down = (w: V3): void => { const { snap, ray } = rig.resolveAt(tool, w); tool.onPointerDown(snap, ray) }
    hover(base)
    down(base)
    key(tool, view.endOnKey)
    const empty = view.empty(base)
    hover(empty)
    hover(empty)
    expect(tool.blockedReason()).toBe(END_ON_REASON)
    return { rig, tool, calls: () => calls }
  }

  const cueGone = (tool: MoveTool, preview: ReturnType<typeof start>['rig']['preview']): void => {
    expect(tool.blockedReason()).toBeNull()
    expect(tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(preview, cueColors().blocked)).toBe(false)
  }

  it('GUARD a kernel-refused typed distance: the cue is gone', () => {
    const r = start(true)
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.calls()).toBeGreaterThan(0)
    cueGone(r.tool, r.rig.preview)
    r.rig.free()
  })

  it('GUARD a typed distance that commits: the cue is gone', () => {
    const r = start(false)
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    cueGone(r.tool, r.rig.preview)
    r.rig.free()
  })
})
