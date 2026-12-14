/**
 * S37 r11 oracle (M21, Move and Move with Copy): a typed distance under the
 * end-on red state KEEPS ITS SIGN. Lock end-on, type -3, Enter: the move runs
 * -3 along the lock's axis; type 3: +3 along it.
 *
 * Observed through the translation of each transform_selection call (as
 * MoveTool.endOnRed). Assumed API: none new.
 */

import { beforeAll, describe, expect, it, vi } from 'vitest'
import { MoveTool } from './MoveTool'
import { END_ON_REASON, VIEWS, initKernel, key, makeBox, makeRig, type EndOnView, type V3 } from './endOnRed.kit'

vi.mock('../platform', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../platform')>()
  return { ...actual, isMac: true, COPY_MODIFIER_KEY: 'Alt', COPY_MODIFIER_LABEL: 'Option' }
})

beforeAll(initKernel)

const BASE: Record<EndOnView['axis'], V3> = { 2: [0.5, 0.5, 0.5], 1: [0.5, 1, 0.25], 0: [1, 0.5, 0.25] }

function typeAndEnter(view: EndOnView, text: string, copy: boolean) {
  const rig = makeRig(view.camera())
  const a = makeBox(rig.scene, 0, 0, 1, 1, 0.5)
  const moves: number[][] = []
  const real = rig.scene.transform_selection.bind(rig.scene)
  vi.spyOn(rig.scene, 'transform_selection').mockImplementation((kinds, ids, ctx, affine, ...rest) => {
    const m = Array.from(affine as Float64Array)
    moves.push([m[3], m[7], m[11]])
    return (real as (...args: unknown[]) => unknown)(kinds, ids, ctx, affine, ...rest) as never
  })
  // A copy goes through one of the duplicate_* calls; read the first 12-number affine each is given.
  for (const name of Object.getOwnPropertyNames(Object.getPrototypeOf(rig.scene)).filter((n) => n.startsWith('duplicate_'))) {
    const realDup = (rig.scene as unknown as Record<string, (...a: unknown[]) => unknown>)[name].bind(rig.scene)
    vi.spyOn(rig.scene as unknown as Record<string, (...a: unknown[]) => unknown>, name).mockImplementation(((...args: unknown[]) => {
      const m = args.find((x) => x instanceof Float64Array && x.length === 12) as Float64Array | undefined
      if (m !== undefined) moves.push([m[3], m[7], m[11]])
      return realDup(...args)
    }) as never)
  }
  const tool = new MoveTool(rig.scene as never, rig.preview, null, [{ kind: 'object', id: a }], vi.fn(), (m: string) => rig.toasts.push(m))
  const base = BASE[view.axis]
  const hover = (w: V3): void => { const { snap, ray } = rig.resolveAt(tool, w); tool.onPointerMove(snap, ray) }
  const down = (w: V3): void => { const { snap, ray } = rig.resolveAt(tool, w); tool.onPointerDown(snap, ray) }
  if (copy) key(tool, 'Alt')
  hover(base)
  down(base)
  key(tool, view.endOnKey)
  const empty = view.empty(base)
  hover(empty)
  hover(empty)
  expect(tool.blockedReason()).toBe(END_ON_REASON) // the state under test is on
  for (const ch of text) key(tool, ch)
  key(tool, 'Enter')
  rig.free()
  return { moves, toasts: rig.toasts }
}

describe.each(VIEWS)('Move, typed sign under the end-on state: $name', (view) => {
  const others = [0, 1, 2].filter((i) => i !== view.axis)

  it('a NEGATIVE typed distance moves opposite the lock axis', () => {
    const r = typeAndEnter(view, '-3', false)
    expect(r.toasts).toEqual([])
    expect(r.moves).toHaveLength(1)
    expect(r.moves[0][view.axis]).toBeCloseTo(-3, 9)
    for (const i of others) expect(r.moves[0][i]).toBeCloseTo(0, 9)
  })

  it('GUARD a positive typed distance moves along the lock axis', () => {
    const r = typeAndEnter(view, '3', false)
    expect(r.toasts).toEqual([])
    expect(r.moves).toHaveLength(1)
    expect(r.moves[0][view.axis]).toBeCloseTo(3, 9)
    for (const i of others) expect(r.moves[0][i]).toBeCloseTo(0, 9)
  })
})

describe('Move with Copy, typed sign under the end-on state (Top view, blue lock)', () => {
  const view = VIEWS[0]

  it('a NEGATIVE typed distance places the copy opposite the lock axis', () => {
    const r = typeAndEnter(view, '-3', true)
    expect(r.toasts).toEqual([])
    expect(r.moves).toHaveLength(1)
    expect(r.moves[0][2]).toBeCloseTo(-3, 9)
    expect(r.moves[0][0]).toBeCloseTo(0, 9)
    expect(r.moves[0][1]).toBeCloseTo(0, 9)
  })

  it('GUARD a positive typed distance places the copy along the lock axis', () => {
    const r = typeAndEnter(view, '3', true)
    expect(r.toasts).toEqual([])
    expect(r.moves).toHaveLength(1)
    expect(r.moves[0][2]).toBeCloseTo(3, 9)
  })
})
