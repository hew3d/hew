/**
 * S37 r11 oracle (M21, Line): a typed distance under the end-on red state
 * KEEPS ITS SIGN. Blue lock, type -3, Enter: the segment runs -3 along the
 * lock's axis; type 3: +3 along it. The pointer cannot say which side, so the
 * sign of the typed value alone does.
 *
 * Observed through the draft_add_segment calls (real kernel, real SnapService).
 * Assumed API: none new (blockedReason() as in LineTool.endOnRed).
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import { LineTool } from './LineTool'
import { END_ON_REASON, VIEWS, initKernel, key, makeRig, type V3 } from './endOnRed.kit'

beforeAll(initKernel)

const ORIGIN: V3 = [0, 0, 0]

describe.each(VIEWS)('Line, typed sign under the end-on state: $name', (view) => {
  const empty = view.empty(ORIGIN)

  function typeAndEnter(text: string) {
    const rig = makeRig(view.camera())
    const segs: number[][] = []
    const real = rig.scene.draft_add_segment.bind(rig.scene)
    vi.spyOn(rig.scene, 'draft_add_segment').mockImplementation((d, ax, ay, az, bx, by, bz) => {
      segs.push([ax, ay, az, bx, by, bz])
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
    expect(tool.blockedReason()).toBe(END_ON_REASON) // the state under test is on
    for (const ch of text) key(tool, ch)
    key(tool, 'Enter')
    rig.free()
    return { segs, toasts: rig.toasts }
  }

  /** The segment's signed run along the lock axis, and its run on the other two. */
  const run = (s: number[]): { along: number; off: number[] } => ({
    along: s[3 + view.axis] - s[view.axis],
    off: [0, 1, 2].filter((i) => i !== view.axis).map((i) => s[3 + i] - s[i]),
  })

  it('a NEGATIVE typed length runs opposite the lock axis', () => {
    const r = typeAndEnter('-3')
    expect(r.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    const { along, off } = run(r.segs[0])
    expect(along).toBeCloseTo(-3, 9)
    for (const o of off) expect(o).toBeCloseTo(0, 9)
  })

  it('GUARD a positive typed length runs along the lock axis', () => {
    const r = typeAndEnter('3')
    expect(r.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    const { along, off } = run(r.segs[0])
    expect(along).toBeCloseTo(3, 9)
    for (const o of off) expect(o).toBeCloseTo(0, 9)
  })
})
