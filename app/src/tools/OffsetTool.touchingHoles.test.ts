/**
 * OffsetTool — a face whose region the kernel refuses with RegionTouchesHole
 * (two holes, or a hole and the outline, share a point) shows the blocked red
 * state, like Push/Pull's, and a click on it does nothing.
 *
 * Option A (no new wasm-api): the tool reads the `RegionTouchesHole` error
 * that `offset_region_preview` already throws (today swallowed as "no ghost")
 * as the blocked verdict. The mock below throws exactly that for the touching
 * regions, as the kernel does at EVERY distance and sign.
 *
 * ASSUMPTIONS the implementation must meet (named in the oracle results):
 *  - The red cue is Push/Pull's: the ghost drawn in `cueColors().blocked`
 *    (here: the region's own outline, since no offset loop exists) and the
 *    reason on `statusHint()`.
 *  - No kernel code tells the two cases apart (both are RegionTouchesHole), so
 *    the tool tells them from the region's rings (listing `outer` / `holes`):
 *    a hole sharing a vertex with the OUTER ring is the "outer edge" case,
 *    otherwise holes sharing a vertex is the "two holes" case.
 *  - The reason is asserted through `statusHint()` (the exact English text),
 *    not through a kernelErrors table key, so the table layout is free.
 *  - Idle hover does not preview in this tool today, so the red is pinned at
 *    the latest point the brief allows: the first pointer move after the pick.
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
const REASON_OUTER =
  'Offset can’t be used on a face where a hole touches the outer edge at a point. Move the hole away first.'

type P = [number, number, number]
const rayAt = (x: number, y: number): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const ring = (pts: Array<[number, number]>): P[] => pts.map(([x, y]) => [x, y, 1])

const OUTER = ring([[0, 0], [2, 0], [2, 2], [0, 2]])
const CTX_FACE = ctxOfPlane([0, 0, 1], [0, 0, 1]) as string
const REGION = 7

// Two square holes sharing the vertex (0.9, 1.2).
const HOLE_A = ring([[0.4, 0.7], [0.9, 0.7], [0.9, 1.2], [0.4, 1.2]])
const HOLE_B = ring([[0.9, 1.2], [1.4, 1.2], [1.4, 1.7], [0.9, 1.7]])
// A triangular hole with a vertex ON the outline's corner (2, 2).
const HOLE_AT_OUTER = ring([[1.2, 1.2], [2, 2], [1.2, 1.6]])
// Separate holes (no shared point).
const HOLE_C = ring([[1.2, 0.3], [1.5, 0.3], [1.5, 0.6], [1.2, 0.6]])
// Two holes sharing a WHOLE edge (0.9,0.7)-(0.9,1.2): the kernel merges these
// into one hole, so they are never refused; the listing may still show two.
const HOLE_D = ring([[0.9, 0.7], [1.2, 0.7], [1.2, 1.2], [0.9, 1.2]])

type Scenario = 'holes' | 'outer' | 'separate' | 'edge'
const SCENES: Record<Scenario, { holes: P[][]; refused: boolean }> = {
  holes: { holes: [HOLE_A, HOLE_B], refused: true },
  outer: { holes: [HOLE_AT_OUTER], refused: true },
  separate: { holes: [HOLE_A, HOLE_C], refused: false },
  edge: { holes: [HOLE_A, HOLE_D], refused: false },
}

function build(kind: Scenario) {
  const { holes, refused } = SCENES[kind]
  const listing: MockListing = {
    units: [ringUnit(2, 31, OUTER, { kind: 'topology', object: 3 })],
    regions: [{ key: REGION, outer: OUTER, holes, over: { object: 3, face: 4 } }],
  }
  const dm = draftMock({ ctxObjects: [3n] })
  const units = planeUnitsMock({ [CTX_FACE]: listing })
  const inner = units.offset_region_preview as (c: string, k: bigint, d: number) => Float64Array
  // The kernel refuses at every distance and sign; the mock's mitred offset
  // would happily draw loops, so the refusal is injected like the kernel's.
  const offset_region_preview = vi.fn((c: string, k: bigint, d: number) => {
    if (refused) throw new Error('RegionTouchesHole: a hole touches the outline or another hole at a point')
    return inner(c, k, d)
  })
  const pick = { object: () => 3n, face: () => 4n, depth: () => 1, instance: () => undefined, free: vi.fn() }
  const scene = {
    ...dm.members,
    draftLog: dm.log,
    history_generation: vi.fn(() => 1n),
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
  const onMeasurement = vi.fn()
  const tool = new OffsetTool(scene, preview, onCommit, onToast, onFaceImprint, onMeasurement)
  return { scene, tool, preview, onCommit, onToast, onFaceImprint, offset_region_preview }
}

type Built = ReturnType<typeof build>
/** Pick on the face (clear of every hole), then move 0.1 inside the bottom edge. */
const pickAndMove = (s: Built) => {
  s.tool.onPointerDown(null, rayAt(0.2, 0.2))
  s.tool.onPointerMove(null, rayAt(0.2, 0.1))
}
const lineColors = (preview: THREE.Group): number[] => {
  const out: number[] = []
  preview.traverse((o) => {
    const m = (o as LineSegments2).material as LineMaterial | undefined
    if ((o as LineSegments2).isLineSegments2 === true && m !== undefined) out.push(m.color.getHex())
  })
  return out
}
const BLOCKED = () => new THREE.Color(cueColors().blocked).getHex()
const nothingCommitted = (s: Built) => {
  expect(s.scene.draft_offset_region).not.toHaveBeenCalled()
  expect(s.scene.draft_begin_ctx).not.toHaveBeenCalled()
  expect(s.scene.draftLog.ended).toBe(0)
  expect(s.onCommit).not.toHaveBeenCalled()
  expect(s.onFaceImprint).not.toHaveBeenCalled()
  expect(s.onToast).not.toHaveBeenCalled()
}

describe('OffsetTool — a face with touching holes is blocked (red) before the click', () => {
  it('two holes touching: first move after the pick shows the red ghost and the exact reason', () => {
    const s = build('holes')
    pickAndMove(s)
    expect(s.tool.statusHint()).toBe(REASON_HOLES)
    const colors = lineColors(s.preview)
    expect(colors.length).toBeGreaterThan(0)
    expect(colors.every((c) => c === BLOCKED())).toBe(true)
  })

  it('a hole touching the outer edge: the outer-edge reason, red ghost', () => {
    const s = build('outer')
    pickAndMove(s)
    expect(s.tool.statusHint()).toBe(REASON_OUTER)
    const colors = lineColors(s.preview)
    expect(colors.length).toBeGreaterThan(0)
    expect(colors.every((c) => c === BLOCKED())).toBe(true)
  })

  it('the red is distance- and sign-independent: outward moves are blocked too', () => {
    const s = build('holes')
    s.tool.onPointerDown(null, rayAt(0.2, 0.2))
    s.tool.onPointerMove(null, rayAt(0.2, -0.3)) // outside the outline: positive
    expect(s.tool.statusHint()).toBe(REASON_HOLES)
    s.tool.onPointerMove(null, rayAt(0.2, 0.02)) // tiny inward
    expect(s.tool.statusHint()).toBe(REASON_HOLES)
  })

  it('the cursor hint carries the reason as well, like Push/Pull', () => {
    const s = build('holes')
    pickAndMove(s)
    expect(s.tool.hoverHint()).toBe(REASON_HOLES)
  })
})

describe('OffsetTool — a click (or Enter) while blocked does nothing', () => {
  it('click at the blocked distance: no draft, no toast, no commit', () => {
    const s = build('holes')
    pickAndMove(s)
    s.tool.onPointerDown(null, rayAt(0.2, 0.1))
    nothingCommitted(s)
    expect(s.tool.statusHint()).toBe(REASON_HOLES) // still showing why
  })

  it('click while blocked on the outer-edge case does nothing either', () => {
    const s = build('outer')
    pickAndMove(s)
    s.tool.onPointerDown(null, rayAt(0.2, 0.1))
    nothingCommitted(s)
  })

  it('a typed distance + Enter while blocked does nothing', () => {
    const s = build('holes')
    pickAndMove(s)
    for (const ch of '0.05') s.tool.onKey({ key: ch, preventDefault: () => {} } as KeyboardEvent)
    s.tool.onKey({ key: 'Enter', preventDefault: () => {} } as KeyboardEvent)
    nothingCommitted(s)
  })
})

describe('OffsetTool — faces that can offset are not red', () => {
  for (const kind of ['separate', 'edge'] as const) {
    it(`${kind} holes: not blocked, ghost in the normal tint, click commits as before`, () => {
      const s = build(kind)
      pickAndMove(s)
      expect(s.tool.statusHint()).not.toBe(REASON_HOLES)
      expect(s.tool.statusHint()).not.toBe(REASON_OUTER)
      const colors = lineColors(s.preview)
      expect(colors.length).toBeGreaterThan(0)
      expect(colors.some((c) => c === BLOCKED())).toBe(false)
      s.tool.onPointerDown(null, rayAt(0.2, 0.1))
      expect((s.scene.draft_offset_region as ReturnType<typeof vi.fn>).mock.calls).toHaveLength(1)
      expect(s.onToast).not.toHaveBeenCalled()
    })
  }
})

describe('OffsetTool — the red clears', () => {
  it('Escape clears the ghost and the reason', () => {
    const s = build('holes')
    pickAndMove(s)
    expect(s.tool.statusHint()).toBe(REASON_HOLES) // red first
    s.tool.onKey({ key: 'Escape', preventDefault: () => {} } as KeyboardEvent)
    expect(s.preview.children).toHaveLength(0)
    expect(s.tool.statusHint()).not.toBe(REASON_HOLES)
    expect(s.tool.hoverHint()).not.toBe(REASON_HOLES)
  })

  it('cancel() (what switching tools calls) clears it', () => {
    const s = build('outer')
    pickAndMove(s)
    expect(s.tool.statusHint()).toBe(REASON_OUTER) // red first
    s.tool.cancel()
    expect(s.preview.children).toHaveLength(0)
    expect(s.tool.statusHint()).not.toBe(REASON_OUTER)
  })

  it('the cursor leaving the plane (no in-plane position) keeps the red ghost and reason while blocked', () => {
    const s = build('holes')
    pickAndMove(s)
    expect(s.tool.statusHint()).toBe(REASON_HOLES) // red first
    s.tool.onPointerMove(null, { origin: [1, 1, 5], direction: [0, 0, 1] })
    expect(s.preview.children.length).toBeGreaterThan(0)
    expect(s.tool.statusHint()).toBe(REASON_HOLES)
  })

  it('a fresh pick after Escape shows the red outline and reason at once', () => {
    const s = build('holes')
    pickAndMove(s)
    expect(s.tool.statusHint()).toBe(REASON_HOLES) // red first
    s.tool.onKey({ key: 'Escape', preventDefault: () => {} } as KeyboardEvent)
    s.tool.onPointerDown(null, rayAt(0.2, 0.2))
    expect(s.preview.children.length).toBeGreaterThan(0)
    expect(s.tool.statusHint()).toBe(REASON_HOLES)
  })
})
