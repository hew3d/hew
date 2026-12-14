/**
 * S37 oracle (ruling ultra-b54c011e): the end-on red state applies in EVERY
 * projection, whenever the shared predicate holds (the snap is the kernel's
 * no-winner fallback, it is the anchor exactly, no source, no projectedFrom,
 * the pick ray is not over the anchor). In perspective the kernel answers the
 * anchor in two geometries (case 4: the eye is within 1/1000 of the anchor
 * distance from the lock line; case 5: no point of the lock line lies in
 * front of the eye for this pointer position). Both must be RED: the blocked
 * state before the click, a click that does nothing (no toast, no history),
 * a typed length that still commits along the lock, a reference hover that
 * commits and is not red. When the lock DOES give a point in front of the
 * eye, nothing is blocked.
 *
 * THIS FILE REPLACES the round-4 guard of the same name, which asserted the
 * opposite ("never blocked in perspective"); the ruling made that guard stale,
 * and the oracle author rewrote it. Rig and assumed API: endOnPerspective.kit.ts.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import { Scene } from '../wasm/pkg/wasm_api.js'
import { LineTool } from './LineTool'
import { cueColors } from './FollowMeTool'
import {
  CASE4, CASE5, END_ON_REASON, FRONT, PERP_RAY, refCorner, REF_STATION, hasColor, initKernel, key, makeAnchorBox,
  makePerspectiveRig, makeRefBox, rayTo, worldPerPixel, type PRig, type PerspCase,
} from './endOnPerspective.kit'

beforeAll(initKernel)

interface Run {
  rig: PRig
  tool: LineTool
  segs: number[][]
  hover: (r?: import('../viewport/math').Ray) => void
  down: (r?: import('../viewport/math').Ray) => void
}

function start(c: PerspCase, opts: { ref?: boolean } = {}): Run {
  const scene = new Scene()
  const rig = makePerspectiveRig(scene) // before the boxes, as endOnRed.kit's makeRig
  makeAnchorBox(scene, c)
  if (opts.ref) makeRefBox(scene, c)
  const segs: number[][] = []
  const real = scene.draft_add_segment.bind(scene)
  vi.spyOn(scene, 'draft_add_segment').mockImplementation((d, ax, ay, az, bx, by, bz) => {
    segs.push([ax, ay, az, bx, by, bz])
    return real(d, ax, ay, az, bx, by, bz)
  })
  const tool = new LineTool(scene as never, rig.preview, vi.fn(), (m: string) => rig.toasts.push(m), vi.fn(), vi.fn())
  tool.updateCamera(rig.cam)
  tool.updateDiskScale(rig.cam, worldPerPixel) // what the Viewport does every frame
  const hover = (r = PERP_RAY): void => {
    const { snap, ray } = rig.resolve(tool, r)
    tool.onPointerMove(snap, ray)
  }
  const down = (r = PERP_RAY): void => {
    const { snap, ray } = rig.resolve(tool, r)
    tool.onPointerDown(snap, ray)
  }
  // First point: a real Endpoint snap on the box corner; then the green lock.
  hover(rayTo(c.anchor))
  down(rayTo(c.anchor))
  key(tool, 'ArrowLeft')
  return { rig, tool, segs, hover, down }
}

const reasonOf = (tool: LineTool): string | null =>
  (tool as unknown as { blockedReason?: () => string | null }).blockedReason?.() ?? null

describe.each([CASE4, CASE5])('Line, perspective, lock answered by the anchor: $name', (c) => {
  it('GUARD sanity: the kernel answers the anchor exactly, on-axis, no source (so the predicate is true; a red failure below is the missing state)', () => {
    const r = start(c)
    const { snap } = r.rig.resolve(r.tool, PERP_RAY)
    expect(snap).not.toBeNull()
    expect([snap!.x, snap!.y, snap!.z]).toEqual(c.anchor)
    expect(snap!.kind).toBe('on-axis')
    expect(snap!.projectedFrom).toBeUndefined()
    r.rig.free()
  })

  it('the blocked state is set (reason, status hint, cursor hint, blocked color)', () => {
    const r = start(c)
    r.hover()
    r.hover()
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    expect(r.tool.statusHint()).toContain(END_ON_REASON)
    expect(r.tool.hoverHint?.() ?? '').toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(true)
    r.rig.free()
  })

  it('the click does nothing: no segment, no toast, no history entry, chain still open and still blocked', () => {
    const r = start(c)
    r.hover()
    r.hover()
    const depth = r.rig.scene.undo_depth()
    const hash = r.rig.scene.state_hash()
    r.down()
    expect(r.segs).toHaveLength(0)
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth)
    expect(r.rig.scene.state_hash()).toBe(hash)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    r.rig.free()
  })

  it('a typed length commits along the lock (no click first), no toast', () => {
    const r = start(c)
    r.hover()
    r.hover()
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    const [ax, ay, az, bx, by, bz] = r.segs[0]
    expect(Math.abs(by - ay)).toBeCloseTo(500, 6)
    expect(bx - ax).toBeCloseTo(0, 9)
    expect(bz - az).toBeCloseTo(0, 9)
    r.rig.free()
  })

  it('a click first (does nothing), then a typed length commits along the lock, with no toast at all', () => {
    const r = start(c)
    r.hover()
    r.hover()
    r.down()
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    expect(Math.abs(r.segs[0][4] - r.segs[0][1])).toBeCloseTo(500, 6)
    r.rig.free()
  })

  it('hovering a reference (a corner of other geometry): NOT red, and the click commits at its station', () => {
    const r = start(c, { ref: true })
    const ray = rayTo(refCorner(c))
    r.hover(ray)
    r.hover(ray)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.down(ray)
    expect(r.rig.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    const end = r.segs[0].slice(3)
    expect(end[0]).toBeCloseTo(c.anchor[0], 6)
    expect(end[1]).toBeCloseTo(REF_STATION, 6)
    expect(end[2]).toBeCloseTo(0, 6)
    r.rig.free()
  })
})

describe('Line, perspective, the lock DOES give a point in front of the eye', () => {
  it('NOT blocked, and the click commits at the nearest lock point, no toast', () => {
    const r = start(FRONT)
    r.hover()
    r.hover()
    const { snap } = r.rig.resolve(r.tool, PERP_RAY)
    expect([snap!.x, snap!.y, snap!.z]).toEqual(FRONT.lockPoint) // GUARD: the kernel's answer
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.down()
    expect(r.rig.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    const end = r.segs[0].slice(3)
    for (let i = 0; i < 3; i++) expect(end[i]).toBeCloseTo(FRONT.lockPoint![i], 6)
    r.rig.free()
  })
})
