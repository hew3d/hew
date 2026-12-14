/**
 * S37 oracle: the END-ON lock red state for the Move tool (real kernel, real
 * SnapService, orthographic camera). Move with Copy shares the same stage and
 * click path (`copyMode`), so the Copy cases here only confirm that.
 *
 * Today: with the lock end-on and the cursor over empty space, a click is
 * "Degenerate: no movement" and SILENTLY resets the gesture to idle. The
 * approved replacement: the blocked state before the click (reason in status
 * and cursor hint, blocked color), a click that does nothing (no toast, no
 * history, gesture stays open), a typed length that still moves along the
 * lock, and a reference hover that moves to the reference's station.
 *
 * GUARD cases pass on the unfixed code. Assumed API: see endOnRed.kit.ts.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import { MoveTool } from './MoveTool'
import { cueColors } from './FollowMeTool'
import { END_ON_REASON, VIEWS, hasColor, initKernel, key, makeBox, makeRig, type EndOnView, type Rig, type V3 } from './endOnRed.kit'

vi.mock('../platform', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../platform')>()
  return { ...actual, isMac: true, COPY_MODIFIER_KEY: 'Alt', COPY_MODIFIER_LABEL: 'Option' }
})

beforeAll(initKernel)

/** Where the pick-up click lands on box A (x 0..1, y 0..1, z 0..0.5), on the face the view sees. */
const BASE: Record<EndOnView['axis'], V3> = { 2: [0.5, 0.5, 0.5], 1: [0.5, 1, 0.25], 0: [1, 0.5, 0.25] }

interface Run {
  rig: Rig
  tool: MoveTool
  commits: ReturnType<typeof vi.fn>
  moves: number[][] // the affine's translation (tx, ty, tz) per transform_selection call
  hover: (w: V3) => void
  down: (w: V3) => void
  base: V3
}

function start(view: EndOnView, opts: { arrow?: string; box?: boolean; copy?: boolean } = {}): Run {
  const rig = makeRig(view.camera())
  const a = makeBox(rig.scene, 0, 0, 1, 1, 0.5)
  if (opts.box) makeBox(rig.scene, 2, 1, 3, 2, 1)
  const moves: number[][] = []
  const real = rig.scene.transform_selection.bind(rig.scene)
  vi.spyOn(rig.scene, 'transform_selection').mockImplementation((kinds, ids, ctx, affine, ...rest) => {
    const m = Array.from(affine as Float64Array)
    moves.push([m[3], m[7], m[11]])
    return (real as (...args: unknown[]) => unknown)(kinds, ids, ctx, affine, ...rest) as never
  })
  const commits = vi.fn()
  const tool = new MoveTool(rig.scene as never, rig.preview, null, [{ kind: 'object', id: a }], commits, (m: string) => rig.toasts.push(m))
  const base = BASE[view.axis]
  const hover = (w: V3): void => {
    const { snap, ray } = rig.resolveAt(tool, w)
    tool.onPointerMove(snap, ray)
  }
  const down = (w: V3): void => {
    const { snap, ray } = rig.resolveAt(tool, w)
    tool.onPointerDown(snap, ray)
  }
  if (opts.copy) key(tool, 'Alt')
  hover(base)
  down(base)
  if (opts.arrow) key(tool, opts.arrow)
  return { rig, tool, commits, moves, hover, down, base }
}

const reasonOf = (tool: MoveTool): string | null =>
  (tool as unknown as { blockedReason?: () => string | null }).blockedReason?.() ?? null

describe.each(VIEWS)('Move, end-on lock: $name', (view) => {
  it('sanity: the pick-up click starts the gesture', () => {
    const r = start(view, { arrow: view.endOnKey })
    expect(r.tool.capturingInput()).toBe(true)
    r.rig.free()
  })

  it('empty space: the blocked state is set (reason, status hint, cursor hint, blocked color)', () => {
    const r = start(view, { arrow: view.endOnKey })
    const empty = view.empty(r.base)
    r.hover(empty)
    r.hover(empty)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    expect(r.tool.statusHint()).toContain(END_ON_REASON)
    expect(r.tool.hoverHint?.() ?? '').toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(true)
    r.rig.free()
  })

  it('empty space: the click does nothing - no move, no toast, no history entry, the gesture stays open (no silent reset)', () => {
    const r = start(view, { arrow: view.endOnKey })
    const empty = view.empty(r.base)
    r.hover(empty)
    r.hover(empty)
    const depth = r.rig.scene.undo_depth()
    const hash = r.rig.scene.state_hash()
    r.down(empty)
    expect(r.moves).toHaveLength(0)
    expect(r.commits).not.toHaveBeenCalled()
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth)
    expect(r.rig.scene.state_hash()).toBe(hash)
    expect(r.tool.capturingInput()).toBe(true) // today: false (silent reset to idle)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    r.rig.free()
  })

  it('GUARD empty space: a typed length moves the object along the lock', () => {
    const r = start(view, { arrow: view.endOnKey })
    const empty = view.empty(r.base)
    r.hover(empty)
    r.hover(empty)
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    expect(r.moves).toHaveLength(1)
    expect(Math.abs(r.moves[0][view.axis])).toBeCloseTo(500, 6)
    for (const i of [0, 1, 2].filter((i) => i !== view.axis)) expect(r.moves[0][i]).toBeCloseTo(0, 9)
    r.rig.free()
  })

  it('GUARD reference hover: NOT blocked, and the click moves to the reference station', () => {
    const r = start(view, { arrow: view.endOnKey, box: true })
    r.hover(view.refHover)
    r.hover(view.refHover)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.down(view.refHover)
    expect(r.rig.toasts).toEqual([])
    expect(r.moves).toHaveLength(1)
    expect(r.moves[0][view.axis]).toBeCloseTo(view.refStation - r.base[view.axis], 6)
    for (const i of [0, 1, 2].filter((i) => i !== view.axis)) expect(r.moves[0][i]).toBeCloseTo(0, 9)
    r.rig.free()
  })

  it('GUARD non-end-on lock: NOT blocked, and the click moves along the lock to the cursor', () => {
    const r = start(view, { arrow: view.sideKey })
    const cursor = view.empty(r.base)
    r.hover(cursor)
    r.hover(cursor)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    r.down(cursor)
    expect(r.rig.toasts).toEqual([])
    expect(r.moves).toHaveLength(1)
    expect(r.moves[0][view.sideAxis]).toBeCloseTo(cursor[view.sideAxis] - r.base[view.sideAxis], 1)
    r.rig.free()
  })
})

describe('Move with Copy, end-on lock (Top view): same state', () => {
  it('empty space: blocked, and the click copies nothing and does not reset', () => {
    const view = VIEWS[0]
    const r = start(view, { arrow: view.endOnKey, copy: true })
    const empty = view.empty(r.base)
    r.hover(empty)
    r.hover(empty)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    const ids = Array.from(r.rig.scene.object_ids())
    r.down(empty)
    expect(Array.from(r.rig.scene.object_ids())).toEqual(ids)
    expect(r.rig.toasts).toEqual([])
    expect(r.tool.capturingInput()).toBe(true)
    r.rig.free()
  })
})

describe('Move, no lock (Top view): unchanged', () => {
  it('GUARD empty space: NOT blocked; the click moves to the cursor', () => {
    const view = VIEWS[0]
    const r = start(view)
    const cursor: V3 = [2.5, 0.5, 0.5]
    r.hover(cursor)
    r.hover(cursor)
    expect(reasonOf(r.tool)).toBeNull()
    r.down(cursor)
    expect(r.rig.toasts).toEqual([])
    expect(r.moves).toHaveLength(1)
    expect(r.moves[0][0]).toBeCloseTo(2, 1)
    r.rig.free()
  })
})
