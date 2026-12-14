/**
 * S37 oracle (ruling ultra-b54c011e) for the Move tool, perspective: the end-on
 * red state applies in every projection. Same geometries as
 * LineTool.endOnPerspective.wasm.test.ts (rig: endOnPerspective.kit.ts):
 * case 4 and case 5 are RED, a lock that gives a point in front of the eye is
 * not. Move keeps the gesture open on the blocked click; a typed length still
 * moves along the lock; a reference hover moves to its station. Move with Copy
 * shares the click path and is confirmed once.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import { Scene } from '../wasm/pkg/wasm_api.js'
import { MoveTool } from './MoveTool'
import { cueColors } from './FollowMeTool'
import {
  CASE4, CASE5, END_ON_REASON, FRONT, PERP_RAY, refCorner, REF_STATION, hasColor, initKernel, key, makeAnchorBox,
  makePerspectiveRig, makeRefBox, rayTo, worldPerPixel, type PRig, type PerspCase,
} from './endOnPerspective.kit'

vi.mock('../platform', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../platform')>()
  return { ...actual, isMac: true, COPY_MODIFIER_KEY: 'Alt', COPY_MODIFIER_LABEL: 'Option' }
})

beforeAll(initKernel)

type R = import('../viewport/math').Ray

interface Run {
  rig: PRig
  tool: MoveTool
  commits: ReturnType<typeof vi.fn>
  moves: number[][]
  hover: (r?: R) => void
  down: (r?: R) => void
}

function start(c: PerspCase, opts: { ref?: boolean; copy?: boolean } = {}): Run {
  const scene = new Scene()
  const rig = makePerspectiveRig(scene) // before the boxes, as endOnRed.kit's makeRig
  const a = makeAnchorBox(scene, c) // the moved object; its corner is the pick-up point and the anchor
  if (opts.ref) makeRefBox(scene, c)
  const moves: number[][] = []
  const real = scene.transform_selection.bind(scene)
  vi.spyOn(scene, 'transform_selection').mockImplementation((kinds, ids, ctx, affine, ...rest) => {
    const m = Array.from(affine as Float64Array)
    moves.push([m[3], m[7], m[11]])
    return (real as (...args: unknown[]) => unknown)(kinds, ids, ctx, affine, ...rest) as never
  })
  const commits = vi.fn()
  const tool = new MoveTool(scene as never, rig.preview, null, [{ kind: 'object', id: a }], commits, (m: string) => rig.toasts.push(m))
  tool.updateDiskScale(rig.cam, worldPerPixel)
  const hover = (r: R = PERP_RAY): void => {
    const { snap, ray } = rig.resolve(tool, r)
    tool.onPointerMove(snap, ray)
  }
  const down = (r: R = PERP_RAY): void => {
    const { snap, ray } = rig.resolve(tool, r)
    tool.onPointerDown(snap, ray)
  }
  if (opts.copy) key(tool, 'Alt')
  hover(rayTo(c.anchor))
  down(rayTo(c.anchor))
  key(tool, 'ArrowLeft')
  return { rig, tool, commits, moves, hover, down }
}

const reasonOf = (tool: MoveTool): string | null =>
  (tool as unknown as { blockedReason?: () => string | null }).blockedReason?.() ?? null

describe.each([CASE4, CASE5])('Move, perspective, lock answered by the anchor: $name', (c) => {
  it('sanity: the pick-up click starts the gesture, and the kernel answers the anchor exactly (GUARD)', () => {
    const r = start(c)
    expect(r.tool.capturingInput()).toBe(true)
    const { snap } = r.rig.resolve(r.tool, PERP_RAY)
    expect([snap!.x, snap!.y, snap!.z]).toEqual(c.anchor)
    expect(snap!.kind).toBe('on-axis')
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

  it('the click does nothing: no move, no toast, no history entry, the gesture stays open (no silent reset)', () => {
    const r = start(c)
    r.hover()
    r.hover()
    const depth = r.rig.scene.undo_depth()
    const hash = r.rig.scene.state_hash()
    r.down()
    expect(r.moves).toHaveLength(0)
    expect(r.commits).not.toHaveBeenCalled()
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth)
    expect(r.rig.scene.state_hash()).toBe(hash)
    expect(r.tool.capturingInput()).toBe(true)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    r.rig.free()
  })

  it('a typed length moves the object along the lock', () => {
    const r = start(c)
    r.hover()
    r.hover()
    for (const ch of '500') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    expect(r.moves).toHaveLength(1)
    expect(Math.abs(r.moves[0][1])).toBeCloseTo(500, 6)
    expect(r.moves[0][0]).toBeCloseTo(0, 9)
    expect(r.moves[0][2]).toBeCloseTo(0, 9)
    r.rig.free()
  })

  it('hovering a reference: NOT red, and the click moves to the reference station', () => {
    const r = start(c, { ref: true })
    const ray = rayTo(refCorner(c))
    r.hover(ray)
    r.hover(ray)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.down(ray)
    expect(r.rig.toasts).toEqual([])
    expect(r.moves).toHaveLength(1)
    expect(r.moves[0][1]).toBeCloseTo(REF_STATION - c.anchor[1], 6)
    expect(r.moves[0][0]).toBeCloseTo(0, 6)
    expect(r.moves[0][2]).toBeCloseTo(0, 6)
    r.rig.free()
  })
})

describe('Move with Copy, perspective, lock answered by the anchor (case 5)', () => {
  it('blocked, and the click copies nothing and does not reset the gesture', () => {
    const r = start(CASE5, { copy: true })
    r.hover()
    r.hover()
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    const ids = Array.from(r.rig.scene.object_ids())
    r.down()
    expect(Array.from(r.rig.scene.object_ids())).toEqual(ids)
    expect(r.rig.toasts).toEqual([])
    expect(r.tool.capturingInput()).toBe(true)
    r.rig.free()
  })
})

describe('Move, perspective, the lock DOES give a point in front of the eye', () => {
  it('NOT blocked, and the click moves to the nearest lock point, no toast', () => {
    const r = start(FRONT)
    r.hover()
    r.hover()
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.down()
    expect(r.rig.toasts).toEqual([])
    expect(r.moves).toHaveLength(1)
    expect(r.moves[0][1]).toBeCloseTo(FRONT.lockPoint![1] - FRONT.anchor[1], 6)
    r.rig.free()
  })
})
