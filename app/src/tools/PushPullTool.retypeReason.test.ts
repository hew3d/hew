/**
 * Round-5 oracle for the touching-holes branch (review TH-r3: D5, D17, D19, D20).
 *
 * Choice for D5 (Guiding Light: the person sees why BEFORE Enter): while a
 * retype entry holds a number the kernel says cannot be built, the retype
 * verdict's reason is what statusHint() and hoverHint() show, even when the
 * pointer rests on a face that has its own hover refusal. Enter on that
 * blocked retype stays a no-op that does not toast; it is never silent
 * because the reason is already visible in the hint.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import * as THREE from 'three'
import { PushPullTool } from './PushPullTool'
import { cueColors } from './FollowMeTool'
import type { Snap } from './types'
import { setLengthUnit, getLengthUnit, setPrecision, DEFAULT_PRECISION } from '../settings/units'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }
const REASON =
  "Pushing all the way through here would leave walls that touch along a single line, which a solid can’t have. Push less than the full thickness."
const SQUARE = new Float32Array([0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0])

function makeSnap(overrides: Partial<Snap> = {}): Snap {
  return { x: 0, y: 0, z: 0, kind: 'ground', ...overrides }
}

function makeFacePick(object: bigint, face: bigint) {
  return { object: () => object, face: () => face, depth: () => 1, instance: () => undefined, free: vi.fn() }
}

function makeScene(): WasmScene {
  return {
    history_generation: vi.fn(() => 1n),
    pick_face: vi.fn(() => makeFacePick(3n, 4n)),
    session_stack: vi.fn(() => []),
    pick_sketch_region: vi.fn(() => undefined),
    pick_sketch_region_in_instance: vi.fn(() => undefined),
    instance_pose: vi.fn(() => new Float64Array([1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0])),
    node_parent: vi.fn(() => undefined),
    face_normal: vi.fn(() => new Float64Array([0, 0, 1])),
    face_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    sketch_plane: vi.fn(() => new Float64Array([0, 0, 0, 0, 0, 1])),
    region_boundary: vi.fn(() => new Float32Array([])),
    face_boundary: vi.fn(() => SQUARE),
    extrude_region: vi.fn(() => 55n),
    push_pull: vi.fn(() => ({
      is_through: () => false, removed_blends: () => [], converted_blends: () => [],
      result_objects: () => new BigUint64Array([]),
      free: vi.fn(),
    })),
    push_pull_in_component: vi.fn(),
    component_member_sketches: vi.fn(() => new BigUint64Array([])),
    extrude_face_as_new_object: vi.fn(() => 42n),
  } as unknown as WasmScene
}

const blockedVerdict = () => ({ blocked: () => true, code: () => 'TouchingHolesThrough', reason: () => REASON, free: vi.fn() })
const okVerdict = () => ({ blocked: () => false, code: () => undefined, reason: () => undefined, free: vi.fn() })

/** Blocked at every depth at or past `thickness` inward (never a pull). */
const throughAt = (thickness: number) => (d: number) => (d <= -thickness + 1e-12 ? blockedVerdict() : okVerdict())

function setup(verdictFor: (d: number) => unknown = throughAt(1)) {
  const scene = makeScene()
  const verdict = vi.fn((_o: bigint, _f: bigint, d: number) => verdictFor(d))
  ;(scene as unknown as Record<string, unknown>).push_pull_verdict = verdict
  const preview = new THREE.Group()
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const tool = new PushPullTool(scene, preview, onCommit, onToast, onMeasurement, vi.fn())
  return { scene, verdict, tool, preview, onCommit, onToast, onMeasurement }
}
type S = ReturnType<typeof setup>

/** The distances the verdict was asked about, in order. */
const asked = (s: S): number[] => s.verdict.mock.calls.map((c) => c[2] as number)
const askedThrough = (s: S): number[] => asked(s).filter((d) => Math.abs(d) >= 1 - 1e-9)

const start = (t: PushPullTool) => t.onPointerDown(makeSnap({ kind: 'endpoint' }), RAY)
const at = (z: number) => makeSnap({ x: 0, y: 0, z, kind: 'endpoint' })
const move = (t: PushPullTool, z: number) => t.onPointerMove(at(z), RAY)
const click = (t: PushPullTool, z: number) => t.onPointerDown(at(z), RAY)
const type = (t: PushPullTool, buf: string) => {
  for (const ch of buf) t.onKey({ key: ch } as KeyboardEvent)
}
const enter = (t: PushPullTool) => t.onKey({ key: 'Enter' } as KeyboardEvent)
const ghostColors = (preview: THREE.Group): number[] => {
  const colors: number[] = []
  preview.traverse((o) => {
    if ((o as THREE.Mesh).isMesh === true) colors.push(((o as THREE.Mesh).material as THREE.MeshBasicMaterial).color.getHex())
  })
  return colors
}
const isRed = (s: S) => {
  const c = ghostColors(s.preview)
  return c.length > 0 && c.every((x) => x === cueColors().blocked)
}
const notRed = (s: S) => ghostColors(s.preview).every((x) => x !== cueColors().blocked)
const nothingCommitted = (s: S) => {
  expect(s.scene.push_pull).not.toHaveBeenCalled()
  expect(s.scene.extrude_face_as_new_object).not.toHaveBeenCalled()
  expect(s.onCommit).not.toHaveBeenCalled()
}


const pushedAt = (s: S): number[] => (s.scene.push_pull as ReturnType<typeof vi.fn>).mock.calls.map((c) => c[2] as number)


const COMPONENT_HINT = 'double-click it to edit the component'

function retypeSetup() {
  let left = 1
  const s = setup((d) => throughAt(left)(d))
  const base = s.scene as unknown as Record<string, unknown>
  let gen = 1n
  const basePush = base.push_pull as (...args: unknown[]) => unknown
  Object.assign(base, {
    history_generation: vi.fn(() => gen),
    push_pull: vi.fn((...args: unknown[]) => {
      const r = basePush(...args)
      if (left === 1) left = 0.5
      gen += 1n
      return r
    }),
    scene_undo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
    scene_redo: vi.fn(() => { gen += 1n; return { free: vi.fn() } }),
  })
  return s
}
const commitPocket = (s: S) => {
  start(s.tool)
  move(s.tool, -0.5)
  click(s.tool, -0.5)
  expect(pushedAt(s)).toHaveLength(1)
  expect(s.tool.statusHint()).toContain('redo the push/pull')
}
/** Rest the pointer on a component face outside its edit session: it has its own hover refusal. */
const hoverRefusedFace = (s: S) => {
  ;(s.scene as unknown as Record<string, unknown>).pick_face = vi.fn(() => ({
    object: () => 3n, face: () => 4n, depth: () => 1, instance: () => 12n, free: vi.fn(),
  }))
  // A fresh ray: picks are memoized per ray.
  s.tool.onPointerMove(makeSnap({ kind: 'on-face' }), { origin: [0.3, 0.3, 5], direction: [0, 0, -1] })
}

describe('D5/D20: a blocked retype explains itself before Enter', () => {
  it('D5: pointer over a face with its own refusal, blocked retype armed: status and hover hints show the retype reason', () => {
    const s = retypeSetup()
    commitPocket(s)
    type(s.tool, '1') // through: blocked
    hoverRefusedFace(s)
    expect(s.tool.statusHint()).toBe(REASON)
    expect(s.tool.hoverHint()).toBe(REASON)
    expect(s.tool.statusHint()).not.toContain(COMPONENT_HINT)
  })

  it('D5: Enter on the blocked retype over a refused face is not silent: the reason is shown, nothing is pushed, no toast', () => {
    const s = retypeSetup()
    commitPocket(s)
    type(s.tool, '1')
    hoverRefusedFace(s)
    enter(s.tool)
    expect(pushedAt(s)).toHaveLength(1)
    expect(s.scene.scene_undo).not.toHaveBeenCalled()
    expect(s.onToast).not.toHaveBeenCalled()
    expect(s.tool.statusHint()).toBe(REASON)
    expect(s.tool.hoverHint()).toBe(REASON)
  })

  it('D5 guard: with no blocked retype, the hovered face\'s own refusal still shows', () => {
    const s = retypeSetup()
    commitPocket(s)
    hoverRefusedFace(s)
    expect(s.tool.hoverHint()).toContain(COMPONENT_HINT)
    expect(s.tool.statusHint()).toContain(COMPONENT_HINT)
  })

  it('D20: idle retype, no hover refusal: hoverHint shows the blocked reason, and is null when the retype is clear', () => {
    const s = retypeSetup()
    commitPocket(s)
    expect(s.tool.hoverHint()).toBeNull()
    type(s.tool, '1')
    expect(s.tool.hoverHint()).toBe(REASON)
    s.tool.onKey({ key: 'Backspace' } as KeyboardEvent)
    type(s.tool, '0.4')
    expect(s.tool.hoverHint()).toBeNull()
  })
})

describe('D17: the click carries its own pointer depth', () => {
  const prevUnit = getLengthUnit()
  beforeEach(() => { setLengthUnit('mm'); setPrecision(0, 'mm') })
  afterEach(() => { setPrecision(DEFAULT_PRECISION.mm, 'mm'); setLengthUnit(prevUnit) })

  it('typed 50 mm, last move inward, click (no move) outward: commits +50 mm (the click sign)', () => {
    const s = setup(() => okVerdict())
    start(s.tool)
    move(s.tool, -0.3)
    type(s.tool, '50')
    click(s.tool, 0.4)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(0.05, 6)
  })

  it('typed 50 mm, last move outward, click (no move) inward: commits -50 mm', () => {
    const s = setup(() => okVerdict())
    start(s.tool)
    move(s.tool, 0.4)
    type(s.tool, '50')
    click(s.tool, -0.3)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(-0.05, 6)
  })

  it('nothing typed, click at a depth different from the last move: commits the click depth', () => {
    const s = setup(() => okVerdict())
    start(s.tool)
    move(s.tool, -0.3)
    click(s.tool, -0.2)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(-0.2, 6)
  })
})

describe('D19: a real double-click sends two pointer-downs (the Viewport skips the phantom one; the tool must survive it)', () => {
  it('first down, second down (the phantom) after a pocket commit: no extra history entry, no toast, no drag left open', () => {
    const s = retypeSetup()
    commitPocket(s)
    const snap = makeSnap({ kind: 'endpoint' })
    s.tool.onPointerDown(snap, RAY) // first click of the double: opens a drag
    s.tool.onPointerDown(snap, RAY) // the phantom second down
    expect(pushedAt(s)).toHaveLength(1) // only the pocket; the two downs commit nothing
    expect(s.scene.scene_undo).not.toHaveBeenCalled()
    // The phantom down at depth 0 may say "Move more"; it must say nothing else.
    for (const c of (s.onToast as ReturnType<typeof vi.fn>).mock.calls) expect(String(c[0])).toContain('Move more')
    move(s.tool, -0.1) // no drag is open: no ghost paints
    expect(ghostColors(s.preview)).toHaveLength(0)
  })

  it('first down, second down, then the double-click event: at most one repeat push (never two), no toast', () => {
    const s = retypeSetup()
    commitPocket(s)
    const snap = makeSnap({ kind: 'endpoint' })
    s.tool.onPointerDown(snap, RAY)
    s.tool.onPointerDown(snap, RAY)
    s.tool.onDoubleClick(snap, RAY)
    expect(pushedAt(s).length).toBeLessThanOrEqual(2)
    for (const c of (s.onToast as ReturnType<typeof vi.fn>).mock.calls) expect(String(c[0])).toContain('Move more')
  })
})

// ------------------------------------------------------------ item 3: typed zero
// A typed 0 (or an amount under the commit threshold, 1e-6 m) counts as
// NOTHING typed for a mouse click: the click commits the pointer depth, no
// toast. Enter on a typed 0 shows the TypedZeroDistance blocked readout, no toast.
describe('item 3: a typed zero is nothing typed for a click, not for Enter', () => {
  const MORE = 'Move more before committing push/pull'
  it.each(['0', '0.0000001'])('typed %s, click at a pocket depth: commits the pointer depth, no toast', (v) => {
    const s = setup(() => okVerdict())
    start(s.tool)
    move(s.tool, -0.4)
    type(s.tool, v)
    click(s.tool, -0.4)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(-0.4, 6)
    expect(s.onToast).not.toHaveBeenCalled()
  })

  it('typed 0, click at a depth different from the last move: commits that click depth', () => {
    const s = setup(() => okVerdict())
    start(s.tool)
    move(s.tool, -0.4)
    type(s.tool, '0')
    click(s.tool, -0.2)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(-0.2, 6)
    expect(s.onToast).not.toHaveBeenCalled()
  })

  it('typed 0, click at a blocked (through) pointer depth: blocked as an untyped click is, no push, no "Move more"', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -1.5)
    type(s.tool, '0')
    click(s.tool, -1.5)
    expect(s.scene.push_pull).not.toHaveBeenCalled()
    expect(s.onToast).not.toHaveBeenCalledWith(MORE, expect.anything())
    expect((s.onToast as ReturnType<typeof vi.fn>).mock.calls.map((c) => String(c[0]))).not.toContain(MORE)
  })

  it('Enter on a typed 0 shows the blocked readout (TypedZeroDistance), no toast, nothing pushed', () => {
    const s = setup(() => okVerdict())
    start(s.tool)
    move(s.tool, -0.4)
    type(s.tool, '0')
    enter(s.tool)
    expect(s.scene.push_pull).not.toHaveBeenCalled()
    expect(s.onToast).not.toHaveBeenCalled()
    expect(s.onMeasurement.mock.calls.at(-1)?.[1]?.blocked?.code).toBe('TypedZeroDistance')
  })

  it('after that Enter the drag is still open, and a click commits the pointer depth with no toast', () => {
    const s = setup(() => okVerdict())
    start(s.tool)
    move(s.tool, -0.4)
    type(s.tool, '0')
    enter(s.tool)
    const toasts = (s.onToast as ReturnType<typeof vi.fn>).mock.calls.length
    click(s.tool, -0.4)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(-0.4, 6)
    expect((s.onToast as ReturnType<typeof vi.fn>).mock.calls.length).toBe(toasts)
  })
})

// ------------------------------------------------- item 4: cached retype verdict
// Before the FIRST commit of a push the tool asks the kernel once more, at
// the through distance (same_from()), and keeps the blocked threshold with
// the retype state. A typed retype is compared against it before Enter
// (this sees a retype that goes THROUGH, which the remaining-distance verdict
// cannot: after the commit the document no longer answers for the object, so
// this mock answers "unblocked" for every distance once committed). The cache
// dies with the retype window: a stale cache cannot survive another face, Esc,
// undo, or any other edit.
describe('item 4: the blocked threshold is cached with the retype window', () => {
  function cacheSetup() {
    const doc = { thick: 1, committed: false, gen: 1n }
    const scene = makeScene() as unknown as Record<string, unknown>
    const verdict = vi.fn((_o: bigint, _f: bigint, d: number) => {
      // After the commit the document cannot judge the through retype.
      const blocked = !doc.committed && d <= -doc.thick + 1e-12
      return {
        blocked: () => blocked,
        code: () => (blocked ? 'TouchingHolesThrough' : undefined),
        reason: () => (blocked ? REASON : undefined),
        same_from: () => (doc.committed ? Number.NaN : doc.thick),
        free: vi.fn(),
      }
    })
    const basePush = (scene.push_pull as (...a: unknown[]) => unknown)
    Object.assign(scene, {
      push_pull_verdict: verdict,
      history_generation: vi.fn(() => doc.gen),
      push_pull: vi.fn((...a: unknown[]) => { const r = basePush(...a); doc.committed = true; doc.gen += 1n; return r }),
      scene_undo: vi.fn(() => { doc.committed = false; doc.gen += 1n; return { free: vi.fn() } }),
      scene_redo: vi.fn(() => { doc.gen += 1n; return { free: vi.fn() } }),
    })
    const preview = new THREE.Group()
    const onCommit = vi.fn()
    const onToast = vi.fn()
    const onMeasurement = vi.fn()
    const tool = new PushPullTool(scene as unknown as WasmScene, preview, onCommit, onToast, onMeasurement, vi.fn())
    return { doc, scene: scene as unknown as WasmScene, verdict, tool, preview, onCommit, onToast, onMeasurement } as S & { doc: typeof doc }
  }
  type C = ReturnType<typeof cacheSetup>
  const pocket = (c: C, z = -0.5) => { move(c.tool, z); click(c.tool, z) }
  const externalEdit = (c: C) => { c.doc.gen += 1n } // a console / plugin / history-panel edit
  const askedPast = (c: C, thick: number) => c.verdict.mock.calls.filter((k) => (k[2] as number) <= -thick + 1e-9)

  it('before the first commit the kernel is asked at the through distance', () => {
    const c = cacheSetup()
    start(c.tool)
    pocket(c)
    expect(pushedAt(c)).toHaveLength(1)
    const pushOrder = (c.scene.push_pull as ReturnType<typeof vi.fn>).mock.invocationCallOrder[0]
    const early = c.verdict.mock.invocationCallOrder.filter((o, i) => o < pushOrder && (c.verdict.mock.calls[i][2] as number) <= -1 + 1e-9)
    expect(early.length).toBeGreaterThanOrEqual(1)
  })

  it.each(['1', '1.5'])('typed %s (through) after a pocket: the reason shows in status and hover BEFORE Enter, and Enter does nothing', (v) => {
    const c = cacheSetup()
    start(c.tool)
    pocket(c)
    type(c.tool, v)
    expect(c.tool.statusHint()).toBe(REASON)
    expect(c.tool.hoverHint()).toBe(REASON)
    enter(c.tool)
    expect(c.scene.scene_undo).not.toHaveBeenCalled()
    expect(pushedAt(c)).toHaveLength(1)
    expect(c.onToast).not.toHaveBeenCalled()
    expect(c.tool.statusHint()).toBe(REASON)
  })

  it('backspacing the blocked entry to a pocket clears the reason and Enter redoes at it', () => {
    const c = cacheSetup()
    start(c.tool)
    pocket(c)
    type(c.tool, '1')
    c.tool.onKey({ key: 'Backspace' } as KeyboardEvent)
    type(c.tool, '0.4')
    expect(c.tool.statusHint()).not.toBe(REASON)
    expect(c.tool.hoverHint()).toBeNull()
    enter(c.tool)
    expect(pushedAt(c)).toHaveLength(2)
    expect(pushedAt(c)[1]).toBeCloseTo(-0.4, 6)
  })

  it.each(['0.6', '0.8', '0.99'])('a retype that does not go through (%s) is not affected by the threshold', (v) => {
    const c = cacheSetup()
    start(c.tool)
    pocket(c)
    type(c.tool, v)
    expect(c.tool.statusHint()).not.toBe(REASON)
    enter(c.tool)
    expect(pushedAt(c)).toHaveLength(2)
    expect(pushedAt(c)[1]).toBeCloseTo(-Number(v), 6)
    expect(c.onToast).not.toHaveBeenCalled()
  })

  it('a pull (outward) retype is not blocked by the inward threshold', () => {
    const c = cacheSetup()
    start(c.tool)
    pocket(c, 0.3)
    type(c.tool, '5')
    expect(c.tool.statusHint()).not.toBe(REASON)
    enter(c.tool)
    expect(pushedAt(c)).toHaveLength(2)
    expect(pushedAt(c)[1]).toBeCloseTo(5, 6)
  })

  describe('a stale cache cannot survive an intervening event', () => {
    // After the event the document is thicker (5 m): a through number of 1 is
    // no longer through. A cache left over from the 1 m plate would still
    // block it.
    const events: Array<[string, (c: C) => void, boolean]> = [
      ['another face clicked', (c) => start(c.tool), true],
      ['Escape', (c) => c.tool.onKey({ key: 'Escape' } as KeyboardEvent), false],
      ['undo', (c) => { c.tool.disarmRetype(); c.doc.committed = false; c.doc.gen += 1n }, false],
      ['a console/plugin/history-panel edit', externalEdit, false],
    ]
    it.each(events)('%s, then the plate is thicker: a new pocket then typed 1 is not blocked by the old threshold', (_n, event, opensDrag) => {
      const c = cacheSetup()
      start(c.tool)
      pocket(c)
      type(c.tool, '1')
      expect(c.tool.statusHint()).toBe(REASON) // control: the cache is live
      event(c)
      c.doc.thick = 5
      c.doc.committed = false
      if (!opensDrag) start(c.tool)
      pocket(c)
      const pushesBefore = pushedAt(c).length
      type(c.tool, '1')
      expect(c.tool.statusHint()).not.toBe(REASON)
      expect(c.tool.hoverHint()).toBeNull()
      enter(c.tool)
      expect(pushedAt(c)).toHaveLength(pushesBefore + 1)
      expect(pushedAt(c).at(-1)).toBeCloseTo(-1, 6)
    })

    it('an edit made while the blocked number is showing: the old reason goes, Enter shows the RetypeEnded blocked readout', () => {
      const c = cacheSetup()
      start(c.tool)
      pocket(c)
      type(c.tool, '1')
      expect(c.tool.statusHint()).toBe(REASON)
      externalEdit(c)
      c.doc.thick = 5
      expect(c.tool.statusHint()).not.toBe(REASON)
      enter(c.tool)
      expect(c.scene.scene_undo).not.toHaveBeenCalled()
      expect(pushedAt(c)).toHaveLength(1)
      expect(c.onToast).not.toHaveBeenCalled()
      expect(c.onMeasurement.mock.calls.at(-1)?.[1]?.blocked?.code).toBe('RetypeEnded') // not silent: red readout
    })

    it('an edit, then a number typed: judged by the current document, not the stale threshold', () => {
      const c = cacheSetup()
      start(c.tool)
      pocket(c)
      externalEdit(c)
      c.doc.thick = 5
      type(c.tool, '1')
      expect(c.tool.statusHint()).not.toBe(REASON)
      enter(c.tool)
      expect(pushedAt(c)).toHaveLength(1)
      expect(c.onToast).not.toHaveBeenCalled()
      expect(c.onMeasurement.mock.calls.at(-1)?.[1]?.blocked?.code).toBe('RetypeEnded') // red readout, never silence
    })

    it('a fresh tool (tool switch) has no threshold', () => {
      const c = cacheSetup()
      start(c.tool)
      pocket(c)
      const fresh = new PushPullTool(c.scene, new THREE.Group(), vi.fn(), vi.fn(), vi.fn(), vi.fn())
      type(fresh, '1')
      expect(fresh.statusHint()).not.toBe(REASON)
    })
  })
})
