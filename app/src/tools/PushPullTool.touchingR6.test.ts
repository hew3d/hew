/**
 * Round-6 oracle for the touching-holes branch (review TH-r3 D4, D8; TH-r4
 * D1, D5, D7, D8, D10, D11). Tests only; written against 629b8b9f.
 *
 * Rulings behind the tests:
 *  - D1: a double-click REPEAT of a push asks the kernel's verdict before it
 *    repeats. A blocked repeat shows the reason (red ghost or the reason in
 *    the status line) and the click does nothing: no push, no toast, no
 *    history entry. A toast under the prevented row touching_holes_through is
 *    a refusal after the click.
 *  - D5: inside a component edit with extrude-as-new on, the commit is an
 *    ordinary push, so a typed THROUGH size is flagged before Enter like any
 *    other.
 *  - r3 D4: after a through cut consumed the object, a typed size the kernel
 *    would refuse is flagged before Enter, not refused after it.
 *  - D7 / D8 / D11: kill tests for three mutants that false-block (a stale
 *    through memo on a thicker plate, an outward pull after a pocket, an
 *    instance scale). They are green today unless a real false block exists.
 *  - r3 D8: the cached verdict dies when the history generation moves, with
 *    no tool-level undo involved.
 *  - r4 D10: a blocked retype hint must not outlive the window it described.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { PushPullTool } from './PushPullTool'
import { cueColors } from './FollowMeTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const REASON =
  "Pushing all the way through here would leave walls that touch along a single line, which a solid can’t have. Push less than the full thickness."
const SQUARE = new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0])
const INSTANCE = 12n

function makeSnap(overrides: Partial<Snap> = {}): Snap {
  return { x: 0, y: 0, z: 0, kind: 'ground', ...overrides }
}

type Report = {
  is_through: () => boolean
  removed_blends: () => never[]
  converted_blends: () => never[]
  result_objects: () => BigUint64Array
  free: () => void
}
const plainReport = (): Report => ({
  is_through: () => false, removed_blends: () => [], converted_blends: () => [],
  result_objects: () => new BigUint64Array([]), free: vi.fn(),
})

type Opts = { component?: boolean; scale?: number }

/** A scene whose verdict follows a mutable plate: a push inward of at least
 *  `thick` (object units) is blocked while the document is the uncommitted
 *  one (`committed` false); once a push is committed the document cannot
 *  judge the through retype (the cache must), as in the real kernel after a
 *  through cut. */
function plateFake(o: Opts = {}) {
  const doc = { thick: 1, committed: false, gen: 1n }
  const scene = {
    history_generation: vi.fn(() => doc.gen),
    pick_face: vi.fn(() => ({
      object: () => 3n, face: () => 4n, depth: () => 1,
      instance: () => (o.component === true ? INSTANCE : undefined), free: vi.fn(),
    })),
    session_stack: vi.fn(() => []),
    pick_sketch_region: vi.fn(() => undefined),
    pick_sketch_region_in_instance: vi.fn(() => undefined),
    instance_pose: vi.fn(() => {
      const s = o.scale ?? 1
      return new Float64Array([s, 0, 0, 0, 0, s, 0, 0, 0, 0, s, 0])
    }),
    node_parent: vi.fn(() => undefined),
    face_normal: vi.fn(() => new Float64Array([0, 0, 1])),
    face_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    region_boundary: vi.fn(() => new Float32Array([])),
    face_boundary: vi.fn(() => SQUARE),
    extrude_region: vi.fn(() => 55n),
    component_member_sketches: vi.fn(() => new BigUint64Array([])),
    extrude_face_as_new_object: vi.fn(() => 42n),
    push_pull_verdict: vi.fn((_o: bigint, _f: bigint, d: number) => {
      const blocked = !doc.committed && d <= -doc.thick + 1e-12
      return {
        blocked: () => blocked,
        code: () => (blocked ? 'TouchingHolesThrough' : undefined),
        reason: () => (blocked ? REASON : undefined),
        same_from: () => (doc.committed ? Number.NaN : doc.thick),
        free: vi.fn(),
      }
    }),
    push_pull: vi.fn((_o: bigint, _f: bigint, _d: number) => { doc.committed = true; doc.gen += 1n; return plainReport() }),
    push_pull_in_component: vi.fn(() => { doc.committed = true; doc.gen += 1n; return plainReport() }),
    scene_undo: vi.fn(() => { doc.committed = false; doc.gen += 1n; return { free: vi.fn() } }),
    scene_redo: vi.fn(() => { doc.committed = true; doc.gen += 1n; return { free: vi.fn() } }),
  }
  const preview = new THREE.Group()
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new PushPullTool(scene as unknown as WasmScene, preview, onCommit, onToast, onMeasurement, vi.fn())
  if (o.component === true) tool.setEditContext({ kind: 'instance', id: INSTANCE, component: 99n })
  return { doc, scene, tool, preview, onCommit, onToast, onMeasurement }
}
type P = ReturnType<typeof plateFake>

const start = (t: PushPullTool) => t.onPointerDown(makeSnap({ kind: 'endpoint' }), RAY)
const at = (z: number) => makeSnap({ x: 0, y: 0, z, kind: 'endpoint' })
const move = (t: PushPullTool, z: number) => t.onPointerMove(at(z), RAY)
const click = (t: PushPullTool, z: number) => t.onPointerDown(at(z), RAY)
const type = (t: PushPullTool, buf: string) => { for (const ch of buf) t.onKey({ key: ch } as KeyboardEvent) }
const enter = (t: PushPullTool) => t.onKey({ key: 'Enter' } as KeyboardEvent)
const pocket = (s: { tool: PushPullTool }, z = -0.5) => { start(s.tool); move(s.tool, z); click(s.tool, z) }

/** The committed push distances, from whichever push entry the scene used. */
const pushes = (s: { scene: { push_pull: unknown; push_pull_in_component: unknown } }): number[] => [
  ...(s.scene.push_pull as ReturnType<typeof vi.fn>).mock.calls.map((c) => c[2] as number),
  ...(s.scene.push_pull_in_component as ReturnType<typeof vi.fn>).mock.calls.map((c) => c[3] as number),
]
const verdictCalls = (s: { scene: { push_pull_verdict: unknown } }) =>
  (s.scene.push_pull_verdict as ReturnType<typeof vi.fn>).mock.calls.map((c) => c[2] as number)
const toasts = (s: { onToast: ReturnType<typeof vi.fn> }) => s.onToast.mock.calls.map((c) => String(c[0]))
const ghostColors = (preview: THREE.Group): number[] => {
  const colors: number[] = []
  preview.traverse((o) => {
    if ((o as THREE.Mesh).isMesh === true) colors.push(((o as THREE.Mesh).material as THREE.MeshBasicMaterial).color.getHex())
  })
  return colors
}
const isRed = (preview: THREE.Group) => {
  const c = ghostColors(preview)
  return c.length > 0 && c.every((x) => x === cueColors().blocked)
}

// ------------------------------------------------------------------ D1 (required)
describe('D1: a double-click repeat asks the verdict first', () => {
  /** A plate where a pocket of 0.5 leaves 0.5, so repeating it goes through.
   *  The kernel also refuses the push itself (as the real one does), so a
   *  repeat that is not asked first toasts AFTER the click. */
  function repeatFake() {
    const s = plateFake()
    const sc = s.scene
    let left = 1
    sc.push_pull_verdict.mockImplementation((_o: bigint, _f: bigint, d: number) => {
      const blocked = d <= -left + 1e-12
      return {
        blocked: () => blocked, code: () => (blocked ? 'TouchingHolesThrough' : undefined),
        reason: () => (blocked ? REASON : undefined), same_from: () => left, free: vi.fn(),
      }
    })
    sc.push_pull.mockImplementation((_o: bigint, _f: bigint, d: number) => {
      if (d <= -left + 1e-12) throw new Error('TouchingHolesThrough: pushing through would leave walls that touch')
      left += d // a pocket of |d| leaves less of the plate
      s.doc.gen += 1n
      return plainReport()
    })
    return s
  }
  const doubleClick = (s: P) => {
    s.tool.onPointerDown(makeSnap({ kind: 'endpoint' }), RAY) // first click of the double: opens a drag
    return s.tool.onDoubleClick(makeSnap({ kind: 'endpoint' }), RAY)
  }

  it('a blocked repeat pushes nothing, toasts nothing, records no history entry', () => {
    const s = repeatFake()
    pocket(s, -0.5) // leaves 0.5: the same push again is through
    expect(pushes(s)).toEqual([-0.5])
    const genBefore = s.doc.gen
    const askedBefore = verdictCalls(s).length
    doubleClick(s)
    expect(pushes(s)).toEqual([-0.5]) // no second push attempt reached the kernel
    expect(toasts(s)).toEqual([]) // a toast here is a refusal after the click
    expect(s.doc.gen).toBe(genBefore)
    expect(s.scene.scene_undo).not.toHaveBeenCalled()
    // ... because the verdict was asked first, at the repeat distance.
    const after = verdictCalls(s).slice(askedBefore)
    expect(after.some((d) => Math.abs(d + 0.5) < 1e-9)).toBe(true)
  })

  it('a blocked repeat shows red (ghost) or the reason (status line) instead of staying silent', () => {
    const s = repeatFake()
    pocket(s, -0.5)
    doubleClick(s)
    const reasonShown = s.tool.statusHint() === REASON || s.tool.hoverHint() === REASON
    expect(reasonShown || isRed(s.preview)).toBe(true)
  })

  it('green guard: a repeat that is not blocked still repeats, once', () => {
    const s = repeatFake()
    pocket(s, -0.3) // leaves 0.7: -0.3 again is fine
    const handled = doubleClick(s)
    expect(handled).toBe(true)
    expect(pushes(s)).toEqual([-0.3, -0.3])
    expect(toasts(s)).toEqual([])
  })
})

// ------------------------------------------------------------------ D5 (required)
describe('D5: a component edit with extrude-as-new on is an ordinary push', () => {
  it('typed through size after a pocket is flagged BEFORE Enter, and Enter changes nothing', () => {
    const s = plateFake({ component: true })
    s.tool.toggleExtrudeAsNew() // Ctrl mode on; inside a component edit it commits an ordinary push
    pocket(s)
    expect(pushes(s)).toEqual([-0.5]) // went through push_pull_in_component, not a new object
    expect(s.scene.extrude_face_as_new_object).not.toHaveBeenCalled()
    type(s.tool, '1')
    expect(s.tool.statusHint()).toBe(REASON)
    expect(s.tool.hoverHint()).toBe(REASON)
    enter(s.tool)
    expect(s.scene.scene_undo).not.toHaveBeenCalled()
    expect(pushes(s)).toEqual([-0.5])
    expect(toasts(s)).toEqual([])
  })

  it('green control: the same scene with the mode off is flagged (the mode flag is the only difference)', () => {
    const s = plateFake({ component: true })
    pocket(s)
    type(s.tool, '1')
    expect(s.tool.statusHint()).toBe(REASON)
  })

  it('green guard: at top level the mode really makes a new object, and a typed size is never judged', () => {
    const s = plateFake()
    s.tool.toggleExtrudeAsNew()
    pocket(s)
    expect(s.scene.extrude_face_as_new_object).toHaveBeenCalled()
    type(s.tool, '1')
    expect(s.tool.statusHint()).not.toBe(REASON)
  })
})

// ------------------------------------------------------------------ r3 D4
describe('r3 D4: a through cut consumed the object, then a typed size the kernel refuses', () => {
  /** The plate is 1 thick. A push through is fine; a pocket whose depth is in
   *  [0.6, 0.8] is the touching-holes refusal (a mid-depth contact). After a
   *  through cut the object is gone: the verdict on it throws, as the real
   *  kernel's does. */
  function consumedFake() {
    const st = { consumed: false, gen: 1n }
    const bandBlocked = (d: number) => d <= -0.6 + 1e-12 && d >= -0.8 - 1e-12
    const scene = {
      ...(plateFake().scene as object),
    } as ReturnType<typeof plateFake>['scene']
    Object.assign(scene, {
      history_generation: vi.fn(() => st.gen),
      push_pull_verdict: vi.fn((_o: bigint, _f: bigint, d: number) => {
        if (st.consumed) throw new Error('NotFound: object 3 is gone')
        const blocked = bandBlocked(d)
        return {
          blocked: () => blocked, code: () => (blocked ? 'TouchingHolesThrough' : undefined),
          reason: () => (blocked ? REASON : undefined), same_from: () => 1, free: vi.fn(),
        }
      }),
      push_pull: vi.fn((_o: bigint, _f: bigint, d: number) => {
        if (st.consumed) throw new Error('NotFound: object 3 is gone')
        if (bandBlocked(d)) throw new Error('TouchingHolesThrough: pushing through would leave walls that touch')
        st.gen += 1n
        if (d <= -1) {
          st.consumed = true
          return { ...plainReport(), is_through: () => true, result_objects: () => new BigUint64Array([10n]) }
        }
        return plainReport()
      }),
      scene_undo: vi.fn(() => { st.consumed = false; st.gen += 1n; return { free: vi.fn() } }),
      scene_redo: vi.fn(() => { st.gen += 1n; return { free: vi.fn() } }),
    })
    const preview = new THREE.Group()
    const onToast = vi.fn()
    const tool = new PushPullTool(scene as unknown as WasmScene, preview, vi.fn(), onToast, vi.fn(), vi.fn())
    return { scene, tool, preview, onCommit: vi.fn(), onToast, doc: st as unknown as P['doc'] } as P
  }
  const throughCut = (s: P) => { start(s.tool); move(s.tool, -1.5); click(s.tool, -1.5) }

  it('setup: the through push is not blocked and consumes the object', () => {
    const s = consumedFake()
    throughCut(s)
    expect(pushes(s)).toEqual([-1.5])
    expect(toasts(s)).toEqual([])
  })

  it('green guard: a size outside the refused band still retypes (0.4)', () => {
    const s = consumedFake()
    throughCut(s)
    type(s.tool, '0.4')
    expect(s.tool.statusHint()).not.toBe(REASON)
    enter(s.tool)
    expect(pushes(s)).toEqual([-1.5, -0.4])
    expect(toasts(s)).toEqual([])
  })
})

// ------------------------------------------------------------------ D7 / D8 / D11 mutant killers
describe('D7: the drag-start reset of the through memo (a stale memo must not false-block a thicker plate)', () => {
  it('drag A goes past the through depth then commits a pocket; drag B on a 5 m plate, typed 1, is not blocked', () => {
    const s = plateFake()
    start(s.tool)
    move(s.tool, -1.5) // through: blocked, the drag remembers the reach 1
    move(s.tool, -0.5)
    click(s.tool, -0.5)
    expect(pushes(s)).toEqual([-0.5])
    // A thicker plate in the next drag (new geometry, nothing committed on it).
    s.doc.thick = 5
    s.doc.committed = false
    s.doc.gen += 1n
    pocket(s, -0.5)
    expect(pushes(s)).toEqual([-0.5, -0.5])
    type(s.tool, '1')
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(s.tool.hoverHint()).toBeNull()
    enter(s.tool)
    expect(pushes(s).at(-1)).toBeCloseTo(-1, 6)
    expect(toasts(s)).toEqual([])
  })
})

describe('D8: the sign check in the cached through branch (an outward pull is not an inward threshold)', () => {
  it('after an inward pocket, typed -1 (an outward pull of 1) is not blocked and Enter pulls +1', () => {
    const s = plateFake()
    pocket(s) // -0.5 inward; the cache holds the inward through threshold (1)
    type(s.tool, '-1')
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(s.tool.hoverHint()).toBeNull()
    enter(s.tool)
    expect(pushes(s)).toHaveLength(2)
    expect(pushes(s)[1]).toBeCloseTo(1, 6)
    expect(toasts(s)).toEqual([])
  })
})

describe('D11: an instance scale is applied to the typed and dragged size', () => {
  it('scale 2: a world drag of 1.5 is local 0.75 on a 1 thick plate: not blocked, and the verdict is asked in local units', () => {
    const s = plateFake({ component: true, scale: 2 })
    start(s.tool)
    move(s.tool, -1.5)
    expect(isRed(s.preview)).toBe(false)
    expect(s.tool.statusHint()).not.toBe(REASON)
    const last = verdictCalls(s).at(-1)!
    expect(Math.abs(last)).toBeCloseTo(0.75, 6)
    click(s.tool, -1.5)
    expect(pushes(s)).toHaveLength(1) // committed (the drag was not blocked)
  })

  it('scale 2: a world drag of 2.5 is local 1.25: blocked, reason shown, nothing committed', () => {
    const s = plateFake({ component: true, scale: 2 })
    start(s.tool)
    move(s.tool, -2.5)
    expect(s.tool.statusHint()).toBe(REASON)
    click(s.tool, -2.5)
    expect(pushes(s)).toHaveLength(0)
  })

  it('scale 2: the retype after a pocket judges typed world sizes in local units (1.5 world is fine, 2 world is through)', () => {
    const s = plateFake({ component: true, scale: 2 })
    pocket(s, -1) // world 1 = local 0.5
    expect(pushes(s)).toEqual([-1])
    type(s.tool, '1.5') // local 0.75: below the through thickness 1
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(s.tool.hoverHint()).toBeNull()
    s.tool.onKey({ key: 'Backspace' } as KeyboardEvent)
    s.tool.onKey({ key: 'Backspace' } as KeyboardEvent)
    s.tool.onKey({ key: 'Backspace' } as KeyboardEvent)
    type(s.tool, '2') // local 1: through
    expect(s.tool.statusHint()).toBe(REASON)
  })

  it('scale 2: a typed 1.5 world after a pocket commits (Enter redoes at -1.5)', () => {
    const s = plateFake({ component: true, scale: 2 })
    pocket(s, -1)
    type(s.tool, '1.5')
    enter(s.tool)
    expect(pushes(s)).toHaveLength(2)
    expect(pushes(s)[1]).toBeCloseTo(-1.5, 6)
    expect(toasts(s)).toEqual([])
  })
})

// ------------------------------------------------------------------ r3 D8: history generation
describe('r3 D8: the cached verdict is dropped when the history generation changes (no tool-level undo)', () => {
  const bumps: Array<[string, (s: P) => void]> = [
    ['a console or plugin edit', (s) => { s.doc.gen += 1n }],
    ['a history-panel redo', (s) => { s.doc.gen += 1n; s.doc.committed = true }],
    ['an undo made by the host without disarming the tool', (s) => { s.doc.committed = false; s.doc.gen += 1n }],
  ]
  it.each(bumps)('%s: the blocked number stops showing, Enter shows the RetypeEnded blocked readout (never silent), and the tool pushes and undoes nothing', (_n, bump) => {
    const s = plateFake()
    pocket(s)
    type(s.tool, '1')
    expect(s.tool.statusHint()).toBe(REASON) // control: the cache is live
    bump(s)
    s.doc.thick = 5 // the document under the window is no longer the one that was judged
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(s.tool.hoverHint()).toBeNull()
    enter(s.tool)
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(s.scene.scene_undo).not.toHaveBeenCalled()
    expect(pushes(s)).toEqual([-0.5])
    expect(toasts(s)).toHaveLength(0)
    expect(s.onMeasurement.mock.calls.at(-1)?.[1]?.blocked?.code).toBe('RetypeEnded')
  })

  it.each(bumps)('%s, then a number typed: judged by nothing (no false block from the old cache)', (_n, bump) => {
    const s = plateFake()
    pocket(s)
    bump(s)
    s.doc.thick = 5
    type(s.tool, '1')
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(s.tool.hoverHint()).toBeNull()
  })
})

// ------------------------------------------------------------------ r4 D10
describe('r4 D10: a blocked retype hint must not outlive its window', () => {
  const closers: Array<[string, (s: P) => void]> = [
    ['the person clicks another face and commits a new push', () => {}],
    ['the host disarms the window (undo) and a new push is committed', (s) => { s.tool.disarmRetype() }],
    ['Escape and a new push', (s) => { s.tool.onKey({ key: 'Escape' } as KeyboardEvent) }],
  ]
  it.each(closers)('%s: the new window opens with nothing typed and no reason showing', (_n, close) => {
    const s = plateFake()
    pocket(s)
    type(s.tool, '1')
    expect(s.tool.statusHint()).toBe(REASON) // control: red is showing
    close(s)
    s.doc.thick = 5
    s.doc.committed = false
    s.doc.gen += 1n
    pocket(s, -0.3) // a new window, nothing typed in it
    expect(pushes(s).at(-1)).toBeCloseTo(-0.3, 6)
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(s.tool.hoverHint()).toBeNull()
  })

  it('and Enter with nothing typed in the new window does nothing at all', () => {
    const s = plateFake()
    pocket(s)
    type(s.tool, '1')
    s.doc.thick = 5
    s.doc.committed = false
    s.doc.gen += 1n
    pocket(s, -0.3)
    const before = pushes(s).length
    enter(s.tool)
    expect(pushes(s)).toHaveLength(before)
    expect(toasts(s)).toEqual([])
  })
})
