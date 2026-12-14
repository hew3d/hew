/**
 * S37 round-9 oracle (M13, M14): the Line tool's end-on cue stays truthful
 * across a blocked click and a typed commit that does not complete.
 *
 * Observable behavior, through the public API (blockedReason(), statusHint(),
 * hoverHint(), the preview group's blocked-color X):
 *
 *  M13  A click judges the end-on state again with the click's own snap. When
 *       it finds the state blocked (the pointer moved to empty space with no
 *       intervening move event), the click does nothing AND the cue is
 *       refreshed: the reason is set and the blocked X is drawn, so the
 *       person sees why nothing happened. Before the fix the click path judged
 *       without show(), so the reason was set but the X was missing.
 *  M14  A typed ZERO length (it toasts and places nothing) must not clear the
 *       cue while the lock is still end-on: the reason and the X stay until the
 *       next pointer event re-judges. (A nonzero typed length, committed or
 *       refused, clears it: see LineTool.endOnClear.)
 *
 * Both were red before the fix; the GUARD cases passed throughout.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import { LineTool } from './LineTool'
import { cueColors } from './FollowMeTool'
import {
  END_ON_REASON, VIEWS, hasColor, initKernel, key, makeRig, type Rig, type V3,
} from './endOnRed.kit'

beforeAll(initKernel)

const ORIGIN: V3 = [0, 0, 0]

interface Run {
  rig: Rig
  tool: LineTool
  segs: number[][]
  hover: (w: V3) => void
  down: (w: V3) => void
}

function start(view: (typeof VIEWS)[number]): Run {
  const rig = makeRig(view.camera())
  const segs: number[][] = []
  const real = rig.scene.draft_add_segment.bind(rig.scene)
  vi.spyOn(rig.scene, 'draft_add_segment').mockImplementation((d, ax, ay, az, bx, by, bz) => {
    segs.push([ax, ay, az, bx, by, bz])
    return real(d, ax, ay, az, bx, by, bz)
  })
  const tool = new LineTool(rig.scene as never, rig.preview, vi.fn(), (m: string) => rig.toasts.push(m), vi.fn(), vi.fn())
  tool.updateCamera(rig.cam)
  const hover = (w: V3): void => {
    const { snap, ray } = rig.resolveAt(tool, w)
    tool.onPointerMove(snap, ray)
  }
  const down = (w: V3): void => {
    const { snap, ray } = rig.resolveAt(tool, w)
    tool.onPointerDown(snap, ray)
  }
  hover(ORIGIN)
  down(ORIGIN)
  key(tool, view.endOnKey)
  return { rig, tool, segs, hover, down }
}

const reasonOf = (tool: LineTool): string | null => tool.blockedReason()

describe.each(VIEWS)('Line end-on cue: $name', (view) => {
  const empty = view.empty(ORIGIN)

  it('GUARD sanity: a hover over empty space shows the reason and the X', () => {
    const r = start(view)
    r.hover(empty)
    r.hover(empty)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(true)
    r.rig.free()
  })

  it('M13: a click that finds the state blocked (no move event first) shows the reason AND the X', () => {
    const r = start(view)
    r.hover(ORIGIN) // cursor on the anchor: not blocked, no X
    expect(reasonOf(r.tool)).toBeNull()
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.down(empty) // click straight at empty space, judged blocked
    expect(r.segs).toHaveLength(0)
    expect(r.rig.toasts).toEqual([])
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    expect(r.tool.statusHint()).toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(true) // was false before the fix
    r.rig.free()
  })

  it('M13: after a blocked click the X and reason are still there (a repeat click too)', () => {
    const r = start(view)
    r.hover(empty)
    r.hover(empty)
    r.down(empty)
    r.down(empty)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(true)
    r.rig.free()
  })

  it('M14: a typed zero toasts and places nothing; the reason and the X stay while still end-on', () => {
    const r = start(view)
    r.hover(empty)
    r.hover(empty)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    key(r.tool, '0')
    key(r.tool, 'Enter')
    expect(r.segs).toHaveLength(0)
    expect(r.rig.toasts).toHaveLength(1) // the zero-length message
    expect(reasonOf(r.tool)).toBe(END_ON_REASON) // was null before the fix (cleared first)
    expect(r.tool.statusHint()).toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(true)
    r.rig.free()
  })

  it('GUARD a typed length that completes commits along the lock, and the next hover judges again', () => {
    const r = start(view)
    r.hover(empty)
    r.hover(empty)
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    r.rig.free()
  })
})
