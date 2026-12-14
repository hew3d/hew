/**
 * Round-2 oracle for the touching-holes verdict in the Push/Pull tool
 * (docs: review/TH, findings M3, M6, M7, M11). Companion of the
 * "a through push the kernel says cannot be built is blocked before the
 * click" describe in PushPullTool.test.ts, which stays as it is.
 *
 * The verdict `push_pull_verdict(object, face, distance)` is mocked: it is
 * blocked at every depth at or past the thickness (1 m), exactly as the
 * kernel answers (a through push past the far wall does not depend on how
 * far past it goes).
 *
 *  M3  the verdict is not recomputed on every pointer move at or past the
 *      through depth. Bucket rule assumed: every depth with |d| >= the
 *      thickness is ONE bucket per face and drag; blind depths are cheap
 *      and are asked each move; click and Enter ask once, with the depth
 *      they commit.
 *  M6  the typed buffer and the pointer agree: the asked distance is the
 *      typed-signed depth (typed magnitude, sign from the pointer unless a
 *      minus was typed), on every pointer move and at Enter.
 *  M7  the verdict is asked at the same display-rounded depth the click
 *      commits.
 *  M11 toggling extrude-as-new mid-drag recomputes the blocked state.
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
  const tool = new PushPullTool(scene, preview, onCommit, onToast, vi.fn(), vi.fn())
  return { scene, verdict, tool, preview, onCommit, onToast }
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

// ---------------------------------------------------------------- M3

describe('M3: the verdict past the through depth is not recomputed on every pointer move', () => {
  it('30 moves at depths past the thickness ask the kernel at most once, and the block stays shown', () => {
    const s = setup()
    start(s.tool)
    for (let i = 0; i < 30; i++) move(s.tool, -1 - i * 0.02)
    expect(askedThrough(s).length).toBeLessThanOrEqual(1)
    expect(askedThrough(s).length).toBeGreaterThanOrEqual(1) // it was asked: the block is real
    expect(s.tool.statusHint()).toBe(REASON)
    expect(isRed(s)).toBe(true)
  })

  it('a detour through blind depths and back to the through bucket still asks it at most once', () => {
    const s = setup()
    start(s.tool)
    for (const z of [-1.0, -1.2, -0.5, -1.4, -0.3, -1.1, -2.0]) move(s.tool, z)
    expect(askedThrough(s).length).toBeLessThanOrEqual(1)
    expect(s.tool.statusHint()).toBe(REASON)
  })

  it('blind depths keep their behavior: every move is asked, and the last one is what is shown', () => {
    const s = setup()
    start(s.tool)
    const zs = [-0.1, -0.2, -0.3, -0.4, -0.5]
    for (const z of zs) move(s.tool, z)
    expect(asked(s)).toHaveLength(zs.length)
    expect(asked(s)[zs.length - 1]).toBeCloseTo(-0.5, 6)
    expect(s.tool.statusHint()).not.toBe(REASON)
  })

  it('the click at a through depth still asks once, with the depth it commits', () => {
    const s = setup()
    start(s.tool)
    for (let i = 0; i < 10; i++) move(s.tool, -1 - i * 0.05)
    const before = asked(s).length
    click(s.tool, -1.5)
    expect(asked(s)).toHaveLength(before + 1)
    expect(asked(s)[before]).toBeCloseTo(-1.5, 6)
    nothingCommitted(s)
    expect(s.tool.statusHint()).toBe(REASON)
  })

  it('Enter at a through depth still asks once, with the typed depth, and commits nothing', () => {
    const s = setup()
    start(s.tool)
    type(s.tool, '-1.5')
    const before = asked(s).length
    enter(s.tool)
    expect(asked(s)).toHaveLength(before + 1)
    expect(asked(s)[before]).toBeCloseTo(-1.5, 6)
    nothingCommitted(s)
  })

  it('a new drag asks again (nothing is remembered across drags) and shows the block after its first move', () => {
    const s = setup()
    start(s.tool)
    for (let i = 0; i < 5; i++) move(s.tool, -1 - i * 0.1)
    expect(askedThrough(s).length).toBeLessThanOrEqual(1)
    s.tool.onKey({ key: 'Escape' } as KeyboardEvent)
    const before = askedThrough(s).length
    start(s.tool)
    for (let i = 0; i < 5; i++) move(s.tool, -1 - i * 0.1)
    expect(askedThrough(s).length).toBeGreaterThan(before)
    expect(askedThrough(s).length).toBeLessThanOrEqual(before + 1)
    expect(s.tool.statusHint()).toBe(REASON)
  })
})

// ---------------------------------------------------------------- M6

describe('M6: the typed buffer and the pointer agree on the blocked state', () => {
  it('drag outward, type 1, nudge the pointer inward, Enter: the flipped -1 is blocked and the block is SHOWN (not a silent no-op)', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, 0.5)
    type(s.tool, '1')
    expect(s.tool.statusHint()).not.toBe(REASON) // +1 is a pull: fine
    move(s.tool, -0.001) // inward, past MIN_INWARD_DRAG_M: typed 1 now means -1
    enter(s.tool)
    expect(asked(s).at(-1)).toBeCloseTo(-1, 6)
    nothingCommitted(s)
    expect(s.onToast).not.toHaveBeenCalled() // no new refusal toast either
    expect(s.tool.statusHint()).toBe(REASON)
    expect(isRed(s)).toBe(true)
  })

  it('typed valid, then the pointer to a depth that flips it to a blocked one: red shows BEFORE the click, asked at the typed-signed depth', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, 0.5)
    type(s.tool, '1') // +1
    move(s.tool, -0.5) // typed 1 is now -1
    expect(asked(s).at(-1)).toBeCloseTo(-1, 6)
    expect(s.tool.statusHint()).toBe(REASON)
    expect(s.tool.hoverHint()).toBe(REASON)
    expect(isRed(s)).toBe(true)
  })

  it('typed blocked, then the pointer to a depth that makes it a committing one: the red clears, asked at the typed-signed depth', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -0.5)
    type(s.tool, '1') // -1: blocked
    expect(s.tool.statusHint()).toBe(REASON)
    move(s.tool, 0.5) // typed 1 is now +1
    expect(asked(s).at(-1)).toBeCloseTo(1, 6)
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(s.tool.hoverHint()).toBeNull()
    expect(notRed(s)).toBe(true)
    enter(s.tool) // and Enter commits the +1 the display now says is fine
    expect(s.scene.push_pull).toHaveBeenCalledTimes(1)
    expect((s.scene.push_pull as ReturnType<typeof vi.fn>).mock.calls[0][2]).toBeCloseTo(1, 6)
  })

  it('guard (green today): an explicit minus fixes the sign, so the pointer cannot change the verdict', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, 0.5)
    type(s.tool, '-1')
    expect(s.tool.statusHint()).toBe(REASON)
    move(s.tool, 0.7)
    expect(s.tool.statusHint()).toBe(REASON)
    move(s.tool, -0.2)
    expect(s.tool.statusHint()).toBe(REASON)
    enter(s.tool)
    nothingCommitted(s)
  })
})

// ---------------------------------------------------------------- M7

describe('M7: the verdict is asked at the depth the click commits (display-rounded)', () => {
  const prevUnit = getLengthUnit()
  beforeEach(() => {
    setLengthUnit('mm')
    setPrecision(0, 'mm')
  })
  afterEach(() => {
    setPrecision(DEFAULT_PRECISION.mm, 'mm')
    setLengthUnit(prevUnit)
  })
  /** A free (non-snapped) drag: the depth is the cursor ray's, unrounded. */
  const free = (z: number): [Snap, Ray] => [
    makeSnap({ x: 0, y: 0, z, kind: 'on-face' }),
    { origin: [1, 0, z], direction: [-1, 0, 0] },
  ]
  const moveFree = (t: PushPullTool, z: number) => t.onPointerMove(...free(z))
  const clickFree = (t: PushPullTool, z: number) => t.onPointerDown(...free(z))

  it('raw -0.9996 m shows as 1000 mm: hover and click agree that it is blocked', () => {
    const s = setup(throughAt(1))
    start(s.tool)
    moveFree(s.tool, -0.9996)
    expect(asked(s).at(-1)).toBeCloseTo(-1, 6) // the rounded depth, not the raw one
    expect(s.tool.statusHint()).toBe(REASON)
    expect(isRed(s)).toBe(true)
    clickFree(s.tool, -0.9996)
    nothingCommitted(s)
    expect(s.tool.statusHint()).toBe(REASON)
  })

  it('raw -0.9994 m shows as 999 mm and the wall is at 999.3 mm: hover and click agree that it is clear', () => {
    const s = setup(throughAt(0.9993))
    start(s.tool)
    moveFree(s.tool, -0.9994)
    expect(asked(s).at(-1)).toBeCloseTo(-0.999, 6)
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(s.tool.hoverHint()).toBeNull()
    expect(notRed(s)).toBe(true)
    clickFree(s.tool, -0.9994)
    expect(s.scene.push_pull).toHaveBeenCalledTimes(1)
    expect((s.scene.push_pull as ReturnType<typeof vi.fn>).mock.calls[0][2]).toBeCloseTo(-0.999, 6)
  })

  it('a hard snap keeps its exact depth: the verdict is asked at the raw depth', () => {
    const s = setup(throughAt(1))
    start(s.tool)
    move(s.tool, -0.9996) // endpoint snap: the depth is exact, not rounded
    expect(asked(s).at(-1)).toBeCloseTo(-0.9996, 9)
    expect(s.tool.statusHint()).not.toBe(REASON)
  })
})

// --------------------------------------------------------------- M11

describe('M11: toggling extrude-as-new mid-drag recomputes the blocked state', () => {
  it('blocked drag, then Ctrl turns it into a new object: the red and the reason go, and the click makes the object', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -1)
    expect(s.tool.statusHint()).toBe(REASON)
    expect(isRed(s)).toBe(true)
    s.tool.toggleExtrudeAsNew()
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(s.tool.hoverHint()).toBeNull()
    expect(notRed(s)).toBe(true)
    click(s.tool, -1)
    expect(s.scene.extrude_face_as_new_object).toHaveBeenCalledTimes(1)
    expect(s.scene.push_pull).not.toHaveBeenCalled()
  })

  it('new-object drag, then Ctrl back to a real push through the wall: the block shows BEFORE the click', () => {
    const s = setup()
    s.tool.toggleExtrudeAsNew()
    start(s.tool)
    move(s.tool, -1)
    expect(s.tool.statusHint()).not.toBe(REASON)
    s.tool.toggleExtrudeAsNew()
    expect(s.tool.statusHint()).toBe(REASON)
    expect(s.tool.hoverHint()).toBe(REASON)
    expect(isRed(s)).toBe(true)
    click(s.tool, -1)
    nothingCommitted(s)
  })

  it('the same holds with a typed depth: toggling re-asks about the typed-signed depth', () => {
    const s = setup()
    start(s.tool)
    type(s.tool, '-1')
    expect(s.tool.statusHint()).toBe(REASON)
    s.tool.toggleExtrudeAsNew()
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(notRed(s)).toBe(true)
    s.tool.toggleExtrudeAsNew()
    expect(s.tool.statusHint()).toBe(REASON)
    expect(isRed(s)).toBe(true)
  })
})
