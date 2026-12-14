/**
 * S37 recon (b): the Line "That click landed on the last point" toast is
 * reachable WITHOUT any lock. Hover the chain's last point so its endpoint
 * snap is acquired, drift a few pixels off, and click: the snap service HOLDS
 * the endpoint (hysteresis, SNAP_BREAK_RADIUS_PX = 16 px) and the chip stays on
 * the last point, but `_isReclick` only counts a click within the reference
 * tolerance (~4 px) of the point as a re-click, so the click toasts.
 *
 * Recommendation (results/S37-red-recon.md): such a click, on a held HARD
 * snap (endpoint) that IS the last point, finishes the chain like a click on
 * the point (the cue shows the point being clicked); the toast stays only as
 * a backstop for non-hard snaps. This file is detachable: it states that
 * recommendation. The first test was red before the fix; the others are guards.
 */
import { beforeAll, describe, expect, it, vi } from 'vitest'
import { LineTool } from './LineTool'
import { VIEWS, initKernel, makeRig, type V3 } from './endOnRed.kit'

beforeAll(initKernel)

const PX = 0.01 // world per pixel of the kit's parallel camera

function run(driftPx: number) {
  const rig = makeRig(VIEWS[0].camera())
  const segs: number[][] = []
  const real = rig.scene.draft_add_segment.bind(rig.scene)
  vi.spyOn(rig.scene, 'draft_add_segment').mockImplementation((d, ax, ay, az, bx, by, bz) => {
    segs.push([ax, ay, az, bx, by, bz])
    return real(d, ax, ay, az, bx, by, bz)
  })
  const tool = new LineTool(rig.scene as never, rig.preview, vi.fn(), (m: string) => rig.toasts.push(m), vi.fn(), vi.fn())
  tool.updateCamera(rig.cam)
  const hover = (w: V3) => { const r = rig.resolveAt(tool, w); tool.onPointerMove(r.snap, r.ray) }
  const down = (w: V3) => { const r = rig.resolveAt(tool, w); tool.onPointerDown(r.snap, r.ray) }
  hover([0, 0, 0]); down([0, 0, 0])
  hover([2, 0.7, 0]); down([2, 0.7, 0]) // last point (2, 0.7, 0)
  hover([2, 0.7, 0]); hover([2, 0.7, 0]) // endpoint snap acquired
  const w: V3 = [2, 0.7 + driftPx * PX, 0]
  hover(w); hover(w)
  const before = segs.length
  down(w)
  return { rig, segs, added: segs.length - before }
}

describe('Line: a click on a held snap of the last point (no lock)', () => {
  it.each([5, 7, 9, 12])('drifted %i px off the held last point: no toast, nothing placed, chain finished', (px) => {
    const r = run(px)
    expect(r.rig.toasts).toEqual([])
    expect(r.added).toBe(0)
    r.rig.free()
  })

  it('GUARD exactly on the last point: finishes the chain, no toast', () => {
    const r = run(0)
    expect(r.rig.toasts).toEqual([])
    expect(r.added).toBe(0)
    r.rig.free()
  })

  it('GUARD 17 px off (past the break radius): the click places a new point, no toast', () => {
    const r = run(17)
    expect(r.rig.toasts).toEqual([])
    expect(r.added).toBe(1)
    r.rig.free()
  })
})
