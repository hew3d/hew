/**
 * S37 oracle: the END-ON lock red state for the Line tool, through the REAL
 * snap service and the REAL compiled kernel (orthographic camera).
 *
 * Approved behavior: when an end-on lock (the lock line runs along the view
 * direction in a parallel projection) makes the inferred point equal the
 * anchor AND no reference is hovered, the tool shows the BLOCKED state before
 * the click (reason in the status hint and the cursor hint, blocked color),
 * the click does nothing (no toast, no history), typing a length still
 * commits along the lock, and hovering a reference commits at that
 * reference's station and is NOT blocked.
 *
 * Cases marked GUARD pass on the unfixed code and must stay green; the rest
 * are red until the state exists. Assumed API: see endOnRed.kit.ts.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import { LineTool } from './LineTool'
import { cueColors } from './FollowMeTool'
import {
  END_ON_REASON, VIEWS, along, hasColor, initKernel, key, makeBox, makeRig, type EndOnView, type Rig, type V3,
} from './endOnRed.kit'

beforeAll(initKernel)

interface Run {
  rig: Rig
  tool: LineTool
  segs: number[][]
  hover: (w: V3) => void
  down: (w: V3) => void
}

const ORIGIN: V3 = [0, 0, 0]

/** A Line tool with its first point placed at the origin, the `arrow` lock held (if any). */
function start(view: EndOnView, opts: { arrow?: string; box?: boolean } = {}): Run {
  const rig = makeRig(view.camera())
  if (opts.box) makeBox(rig.scene, 2, 1, 3, 2, 1)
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
  if (opts.arrow) key(tool, opts.arrow)
  return { rig, tool, segs, hover, down }
}

/** The tool's blocked reason through the assumed API (null when the API is missing: red today). */
const reasonOf = (tool: LineTool): string | null =>
  (tool as unknown as { blockedReason?: () => string | null }).blockedReason?.() ?? null

describe.each(VIEWS)('Line, end-on lock: $name', (view) => {
  const empty = view.empty(ORIGIN)

  it('empty space: the blocked state is set (reason, status hint, cursor hint, blocked color)', () => {
    const r = start(view, { arrow: view.endOnKey })
    r.hover(empty)
    r.hover(empty)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    expect(r.tool.statusHint()).toContain(END_ON_REASON)
    expect(r.tool.hoverHint?.() ?? '').toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(true)
    r.rig.free()
  })

  it('empty space: the click does nothing - no segment, no toast, no history entry, chain still open', () => {
    const r = start(view, { arrow: view.endOnKey })
    r.hover(empty)
    r.hover(empty)
    const depth = r.rig.scene.undo_depth()
    const hash = r.rig.scene.state_hash()
    r.down(empty)
    expect(r.segs).toHaveLength(0)
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth)
    expect(r.rig.scene.state_hash()).toBe(hash)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON) // still blocked, gesture still open
    r.rig.free()
  })

  it('GUARD empty space: a typed length commits along the lock', () => {
    const r = start(view, { arrow: view.endOnKey })
    r.hover(empty)
    r.hover(empty)
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    const [ax, ay, az, bx, by, bz] = r.segs[0]
    const d = [bx - ax, by - ay, bz - az]
    expect(Math.abs(d[view.axis])).toBeCloseTo(500, 6)
    for (const i of [0, 1, 2].filter((i) => i !== view.axis)) expect(d[i]).toBeCloseTo(0, 9)
    r.rig.free()
  })

  it('empty space: a click first (does nothing), then a typed length still commits along the lock, with no toast at all', () => {
    const r = start(view, { arrow: view.endOnKey })
    r.hover(empty)
    r.hover(empty)
    r.down(empty)
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    const [ax, ay, az, bx, by, bz] = r.segs[0]
    const d = [bx - ax, by - ay, bz - az]
    expect(Math.abs(d[view.axis])).toBeCloseTo(500, 6)
    for (const i of [0, 1, 2].filter((i) => i !== view.axis)) expect(d[i]).toBeCloseTo(0, 9)
    r.rig.free()
  })

  it('GUARD reference hover (a corner of other geometry): NOT blocked, and the click commits at its station', () => {
    const r = start(view, { arrow: view.endOnKey, box: true })
    r.hover(view.refPoint)
    r.hover(view.refPoint)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.down(view.refPoint)
    expect(r.rig.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    const end = r.segs[0].slice(3)
    const want = along(ORIGIN, view.axis, view.refStation)
    for (let i = 0; i < 3; i++) expect(end[i]).toBeCloseTo(want[i], 6)
    r.rig.free()
  })

  it('GUARD non-end-on lock: NOT blocked, and the click commits along the lock to the cursor', () => {
    const r = start(view, { arrow: view.sideKey })
    const cursor = view.empty(ORIGIN)
    r.hover(cursor)
    r.hover(cursor)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    r.down(cursor)
    expect(r.rig.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    const [ax, ay, az, bx, by, bz] = r.segs[0]
    const d = [bx - ax, by - ay, bz - az]
    expect(Math.abs(d[view.sideAxis])).toBeCloseTo(Math.abs(cursor[view.sideAxis]), 2)
    for (const i of [0, 1, 2].filter((i) => i !== view.sideAxis)) expect(d[i]).toBeCloseTo(0, 9)
    r.rig.free()
  })

  it('GUARD cursor back ON the anchor: not blocked, and a click there ends the chain with no toast', () => {
    const r = start(view, { arrow: view.endOnKey })
    r.hover(empty)
    r.hover(ORIGIN)
    r.hover(ORIGIN)
    expect(reasonOf(r.tool)).toBeNull()
    r.down(ORIGIN)
    expect(r.segs).toHaveLength(0)
    expect(r.rig.toasts).toEqual([])
    r.rig.free()
  })
})

describe('Line, no lock (Top view): unchanged', () => {
  const top = VIEWS[0]
  it('GUARD empty space: NOT blocked; the click commits a segment to the cursor, no toast', () => {
    const r = start(top)
    const cursor: V3 = [2, 1.5, 0]
    r.hover(cursor)
    r.hover(cursor)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    r.down(cursor)
    expect(r.rig.toasts).toEqual([])
    expect(r.segs).toHaveLength(1)
    expect(r.segs[0][3]).toBeCloseTo(2, 1)
    expect(r.segs[0][4]).toBeCloseTo(1.5, 1)
    r.rig.free()
  })
})
