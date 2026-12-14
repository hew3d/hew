/**
 * Round-7 oracle for the touching-holes Offset (review TH-r6 D1, D2, D4, D8,
 * D18). Tests only; written against 0af23523. Reuses the harness shape of
 * OffsetTool.touchingHoles.test.ts, with a mutable kernel state so a test can
 * play undo and redo.
 *
 * Rulings behind the tests:
 *  - D1: red and the reason are shown AT THE PICK, before any pointer move;
 *    a click or typed Enter before a move does nothing, and the reason is on
 *    screen while it does nothing.
 *  - D2: an undo or redo (history generation change) during an open drag is
 *    followed: the tool re-probes or cancels. The test bumps the generation
 *    and calls `onHistoryChanged` if the tool has it, so either mechanism
 *    (a hook or a generation check on the next move) satisfies it.
 *  - D8: whenever a click is a no-op because of the block, the reason is on
 *    screen. A click then never silently does nothing.
 *  - D4: only RegionTouchesHole blocks; any other probe error does not.
 *  - D18: a fresh pick after Escape reads the real state.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { OffsetTool } from './OffsetTool'
import { cueColors } from './FollowMeTool'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { ctxOfPlane } from './planeUnits'
import { draftMock, type DraftLog } from './draftMock'
import { planeUnitsMock, ringUnit, type MockListing } from './planeUnitsMock'
import type { LineSegments2 } from 'three/examples/jsm/lines/LineSegments2.js'
import type { LineMaterial } from 'three/examples/jsm/lines/LineMaterial.js'

const REASON_HOLES =
  'Offset can’t be used on a face where two holes touch at a point. Move one hole away first.'

type P = [number, number, number]
const rayAt = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const OFF_PLANE: Ray = { origin: [1, 1, 5], direction: [0, 0, 1] }
const ring = (pts: Array<[number, number]>): P[] => pts.map(([x, y]) => [x, y, 1])
const OUTER = ring([[0, 0], [2, 0], [2, 2], [0, 2]])
const CTX_FACE = ctxOfPlane([0, 0, 1], [0, 0, 1]) as string
const REGION = 7
const HOLE_A = ring([[0.4, 0.7], [0.9, 0.7], [0.9, 1.2], [0.4, 1.2]])
const HOLE_B = ring([[0.9, 1.2], [1.4, 1.2], [1.4, 1.7], [0.9, 1.7]])

function build(initial: { refused: boolean; error?: string }) {
  const kernel = { refused: initial.refused, error: initial.error ?? 'RegionTouchesHole: a hole touches the outline or another hole at a point', gen: 1n }
  const listing: MockListing = {
    units: [ringUnit(2, 31, OUTER, { kind: 'topology', object: 3 })],
    regions: [{ key: REGION, outer: OUTER, holes: [HOLE_A, HOLE_B], over: { object: 3, face: 4 } }],
  }
  const dm = draftMock({ ctxObjects: [3n] })
  const units = planeUnitsMock({ [CTX_FACE]: listing })
  const inner = units.offset_region_preview as (c: string, k: bigint, d: number) => Float64Array
  const offset_region_preview = vi.fn((c: string, k: bigint, d: number) => {
    if (kernel.refused) throw new Error(kernel.error)
    return inner(c, k, d)
  })
  const pick = { object: () => 3n, face: () => 4n, depth: () => 1, instance: () => undefined, free: vi.fn() }
  const scene = {
    ...dm.members,
    draftLog: dm.log,
    history_generation: vi.fn(() => kernel.gen),
    pick_face: vi.fn(() => pick),
    session_stack: vi.fn(() => []),
    pick_sketch_region: vi.fn(() => undefined),
    pick_sketch_region_in_instance: vi.fn(() => undefined),
    pick_sketch_edge: vi.fn(() => undefined),
    sketch_edge_endpoints: vi.fn(() => undefined),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 1, 0, 0, 1])),
    face_plane: vi.fn(() => new Float64Array([0, 0, 1, 0, 0, 1])),
    face_normal: vi.fn(() => new Float64Array([0, 0, 1])),
    instance_pose: vi.fn(() => new Float64Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0])),
    node_parent: vi.fn(() => undefined),
    ...units,
    offset_region_preview,
  } as unknown as WasmScene & { draftLog: DraftLog }
  const preview = new THREE.Group()
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const onFaceImprint = vi.fn()
  const tool = new OffsetTool(scene, preview, onCommit, onToast, onFaceImprint, vi.fn())
  /** Play an undo or redo: the kernel state changes, the generation moves, and
   *  the host tells the tool if the tool listens. */
  const historyChange = (refusedNow: boolean) => {
    kernel.refused = refusedNow
    kernel.gen += 1n
    ;(tool as unknown as { onHistoryChanged?: () => void }).onHistoryChanged?.()
  }
  return { scene, tool, preview, onCommit, onToast, onFaceImprint, kernel, historyChange }
}
type Built = ReturnType<typeof build>

const key = (s: Built, k: string) => s.tool.onKey({ key: k, preventDefault: () => {} } as KeyboardEvent)
const pick = (s: Built) => s.tool.onPointerDown(null, rayAt(0.2, 0.2))
const moveIn = (s: Built, y = 0.1) => s.tool.onPointerMove(null, rayAt(0.2, y))
const clickIn = (s: Built, y = 0.1) => s.tool.onPointerDown(null, rayAt(0.2, y))
const lineColors = (preview: THREE.Group): number[] => {
  const out: number[] = []
  preview.traverse((o) => {
    const m = (o as LineSegments2).material as LineMaterial | undefined
    if ((o as LineSegments2).isLineSegments2 === true && m !== undefined) out.push(m.color.getHex())
  })
  return out
}
const BLOCKED = () => new THREE.Color(cueColors().blocked).getHex()
const isRed = (s: Built) => {
  const c = lineColors(s.preview)
  return c.length > 0 && c.every((x) => x === BLOCKED())
}
const redWithReason = (s: Built) => {
  expect(s.tool.statusHint()).toBe(REASON_HOLES)
  expect(s.tool.hoverHint()).toBe(REASON_HOLES)
  expect(isRed(s)).toBe(true)
}
const notRed = (s: Built) => {
  expect(s.tool.statusHint()).not.toBe(REASON_HOLES)
  expect(s.tool.hoverHint()).not.toBe(REASON_HOLES)
  expect(lineColors(s.preview).some((c) => c === BLOCKED())).toBe(false)
}
const draftCalls = (s: Built) => (s.scene.draft_offset_region as ReturnType<typeof vi.fn>).mock.calls.length
const nothingCommitted = (s: Built) => {
  expect(draftCalls(s)).toBe(0)
  expect(s.scene.draft_begin_ctx).not.toHaveBeenCalled()
  expect(s.scene.draftLog.ended).toBe(0)
  expect(s.onCommit).not.toHaveBeenCalled()
  expect(s.onFaceImprint).not.toHaveBeenCalled()
  expect(s.onToast).not.toHaveBeenCalled()
}

describe('r7 D1: the red and the reason appear at the pick, before any pointer move', () => {
  it('after the pick alone: red ghost, status line and cursor hint all carry the reason', () => {
    const s = build({ refused: true })
    pick(s)
    redWithReason(s)
  })

  it('a click before any move does nothing, and the reason is on screen', () => {
    const s = build({ refused: true })
    pick(s)
    clickIn(s)
    nothingCommitted(s)
    redWithReason(s)
  })

  it('a typed distance and Enter before any move does nothing, and the reason is on screen', () => {
    const s = build({ refused: true })
    pick(s)
    for (const ch of '0.05') key(s, ch)
    key(s, 'Enter')
    nothingCommitted(s)
    expect(s.tool.statusHint()).toBe(REASON_HOLES)
    expect(isRed(s)).toBe(true)
  })

  it('green control: an unblocked pick is not red', () => {
    const s = build({ refused: false })
    pick(s)
    notRed(s)
  })
})

describe('r7 D2: undo or redo during an open drag is followed', () => {
  it('undo removes the touching state: the red does not stay, and the drag is not stuck', () => {
    const s = build({ refused: true })
    pick(s)
    moveIn(s)
    redWithReason(s)
    s.historyChange(false)
    moveIn(s, 0.12)
    notRed(s)
    clickIn(s, 0.12)
    notRed(s)
    // Not stuck: the click either committed an offset or the tool was
    // cancelled and nothing is left drawn; it never sits red.
    expect(s.onToast).not.toHaveBeenCalled()
  })

  it('undo, then a click: if the drag is still open it commits (it is not a silent no-op)', () => {
    const s = build({ refused: true })
    pick(s)
    moveIn(s)
    s.historyChange(false)
    moveIn(s, 0.12)
    clickIn(s, 0.12)
    const cancelled = s.preview.children.length === 0 && draftCalls(s) === 0
    const committed = draftCalls(s) === 1
    expect(cancelled || committed).toBe(true)
    expect(s.tool.statusHint()).not.toBe(REASON_HOLES)
  })

  it('redo restores the touching state during an unblocked drag: red follows and a click commits nothing', () => {
    const s = build({ refused: false })
    pick(s)
    moveIn(s)
    notRed(s)
    s.historyChange(true)
    moveIn(s, 0.12)
    // Either the tool cancelled (nothing drawn, no stale pass-through) or it
    // re-probed and shows red with the reason.
    const cancelled = s.preview.children.length === 0
    if (!cancelled) redWithReason(s)
    clickIn(s, 0.12)
    expect(draftCalls(s)).toBe(0)
    expect(s.onToast).not.toHaveBeenCalled() // never a refusal after the click
    expect(s.onCommit).not.toHaveBeenCalled()
  })

  it('redo, then typed Enter: nothing commits and nothing toasts', () => {
    const s = build({ refused: false })
    pick(s)
    moveIn(s)
    s.historyChange(true)
    moveIn(s, 0.12)
    for (const ch of '0.05') key(s, ch)
    key(s, 'Enter')
    expect(draftCalls(s)).toBe(0)
    expect(s.onToast).not.toHaveBeenCalled()
  })

  it('after undo and Escape nothing is left on screen', () => {
    const s = build({ refused: true })
    pick(s)
    moveIn(s)
    s.historyChange(false)
    key(s, 'Escape')
    expect(s.preview.children).toHaveLength(0)
    notRed(s)
  })

  it('after redo and Escape nothing is left on screen', () => {
    const s = build({ refused: false })
    pick(s)
    moveIn(s)
    s.historyChange(true)
    moveIn(s, 0.12)
    key(s, 'Escape')
    expect(s.preview.children).toHaveLength(0)
    notRed(s)
  })
})

describe('r7 D8: while a click is a no-op because of the block, the reason stays on screen', () => {
  it('a move under 1e-6 from the edge, then a click: no-op with the reason visible', () => {
    const s = build({ refused: true })
    pick(s)
    moveIn(s)
    moveIn(s, 1e-8)
    clickIn(s)
    expect(draftCalls(s)).toBe(0)
    expect(s.onToast).not.toHaveBeenCalled()
    expect(s.tool.statusHint()).toBe(REASON_HOLES)
  })

  it('a move under 1e-6 from the edge, then typed Enter: no-op with the reason visible', () => {
    const s = build({ refused: true })
    pick(s)
    moveIn(s, 1e-8)
    for (const ch of '0.05') key(s, ch)
    key(s, 'Enter')
    expect(draftCalls(s)).toBe(0)
    expect(s.tool.statusHint()).toBe(REASON_HOLES)
  })

  it('an off-plane move, then an in-plane click: no-op with the reason visible', () => {
    const s = build({ refused: true })
    pick(s)
    moveIn(s)
    s.tool.onPointerMove(null, OFF_PLANE)
    clickIn(s)
    expect(draftCalls(s)).toBe(0)
    expect(s.onToast).not.toHaveBeenCalled()
    expect(s.tool.statusHint()).toBe(REASON_HOLES)
  })

  it('an off-plane move, then typed Enter: no-op with the reason visible', () => {
    const s = build({ refused: true })
    pick(s)
    moveIn(s)
    s.tool.onPointerMove(null, OFF_PLANE)
    for (const ch of '0.05') key(s, ch)
    key(s, 'Enter')
    expect(draftCalls(s)).toBe(0)
    expect(s.tool.statusHint()).toBe(REASON_HOLES)
  })
})

describe('r7 D4: only RegionTouchesHole blocks', () => {
  for (const error of ['UnknownRegion: region 7 is gone', 'boom (no code at all)']) {
    it(`a probe that throws "${error}" is not blocked: no red, and a click commits`, () => {
      const s = build({ refused: true, error })
      pick(s)
      moveIn(s)
      notRed(s)
      clickIn(s)
      expect(draftCalls(s)).toBe(1)
    })
  }
})

describe('r7 D18: a fresh pick after Escape reads the real state', () => {
  it('the hole was moved away meanwhile: the fresh pick shows no reason, no red, and a move and click commit', () => {
    const s = build({ refused: true })
    pick(s)
    moveIn(s)
    key(s, 'Escape')
    s.kernel.refused = false
    pick(s)
    notRed(s)
    moveIn(s)
    notRed(s)
    clickIn(s)
    expect(draftCalls(s)).toBe(1)
  })

  it('the touch is still there: the fresh pick shows the reason again at once', () => {
    const s = build({ refused: true })
    pick(s)
    moveIn(s)
    key(s, 'Escape')
    expect(s.tool.statusHint()).not.toBe(REASON_HOLES)
    pick(s)
    redWithReason(s)
  })
})
