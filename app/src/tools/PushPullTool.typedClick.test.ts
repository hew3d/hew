/**
 * A mouse click while a number is typed commits the TYPED value, exactly
 * like Enter: the ghost and the red/blue cue already judge the typed depth,
 * so the click must act on what the person sees. (Behavior change for every
 * Push/Pull, holes or not.) The verdict `push_pull_verdict` is mocked as in
 * PushPullTool.verdict.test.ts: blocked at every depth of 1 m or more
 * inward.
 *
 *  (i)   typed pocket depth, pointer at a through depth: the click commits
 *        the typed pocket.
 *  (ii)  typed through depth, pointer at a pocket depth: the click does NOT
 *        commit the pointer's pocket; blocked is blocked (red before the
 *        click, the click does nothing, no toast), as Enter does.
 *  (iii) an ordinary face with no holes: typed 50 mm, pointer elsewhere,
 *        the click commits 50 mm. Nothing typed: the click commits the
 *        pointer depth as before.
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


const pushedAt = (s: S): number[] => (s.scene.push_pull as ReturnType<typeof vi.fn>).mock.calls.map((c) => c[2] as number)

describe('a click commits the typed value, like Enter', () => {
  it('(i) typed pocket depth, pointer at a through depth: the click commits the typed pocket', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -1.5) // the pointer is past the far side
    type(s.tool, '0.5') // typed -0.5: a pocket
    expect(notRed(s)).toBe(true) // the ghost shows the typed pocket, clear
    expect(s.tool.statusHint()).not.toBe(REASON)
    click(s.tool, -1.5)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(-0.5, 6)
    expect(s.onToast).not.toHaveBeenCalled()
  })

  it('(i) the click commits the same depth Enter does', () => {
    const viaClick = setup()
    start(viaClick.tool)
    move(viaClick.tool, -1.5)
    type(viaClick.tool, '0.5')
    click(viaClick.tool, -1.5)
    const viaEnter = setup()
    start(viaEnter.tool)
    move(viaEnter.tool, -1.5)
    type(viaEnter.tool, '0.5')
    enter(viaEnter.tool)
    expect(pushedAt(viaClick)).toEqual(pushedAt(viaEnter))
    expect(pushedAt(viaEnter)).toHaveLength(1)
  })

  it('(ii) typed through depth, pointer at a pocket depth: red before the click, the click commits nothing', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -0.5)
    type(s.tool, '2') // typed -2: through, blocked
    expect(isRed(s)).toBe(true)
    click(s.tool, -0.5) // the pointer's own depth is a fine pocket; it must NOT commit
    nothingCommitted(s)
    expect(s.onToast).not.toHaveBeenCalled()
    expect(isRed(s)).toBe(true) // still blocked, drag still open
    expect(s.tool.statusHint()).toBe(REASON) // the one reason sentence
    // Enter behaves the same.
    enter(s.tool)
    nothingCommitted(s)
    expect(s.onToast).not.toHaveBeenCalled()
    expect(s.tool.statusHint()).toBe(REASON)
  })

  it('(ii) after the blocked click, backspacing the entry back to a pocket lets the next click commit the typed pocket', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -0.5)
    type(s.tool, '2')
    click(s.tool, -0.5)
    nothingCommitted(s)
    s.tool.onKey({ key: 'Backspace' } as KeyboardEvent)
    type(s.tool, '0.3')
    click(s.tool, -0.5)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(-0.3, 6)
  })

  it('(ii) the verdict for the click is asked at the typed depth, never at the pointer depth alone', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -0.5)
    type(s.tool, '2')
    click(s.tool, -0.5)
    expect(asked(s).at(-1)).toBeCloseTo(-2, 6)
  })

  it('guard: nothing typed, the click commits the pointer depth', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -0.5)
    click(s.tool, -0.5)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(-0.5, 6)
  })

  it('nothing typed, a click at a through depth is blocked as before (red today only for the new reason sentence)', () => {
    const s = setup()
    start(s.tool)
    move(s.tool, -1.5)
    click(s.tool, -1.5)
    nothingCommitted(s)
    expect(s.tool.statusHint()).toBe(REASON)
  })
})

describe('(iii) an ordinary face with no holes', () => {
  const prevUnit = getLengthUnit()
  beforeEach(() => {
    setLengthUnit('mm')
    setPrecision(0, 'mm')
  })
  afterEach(() => {
    setPrecision(DEFAULT_PRECISION.mm, 'mm')
    setLengthUnit(prevUnit)
  })
  const clear = () => setup(() => okVerdict())

  it('typed 50 mm, pointer elsewhere: the click commits 50 mm (inward, the pointer side)', () => {
    const s = clear()
    start(s.tool)
    move(s.tool, -0.3)
    type(s.tool, '50')
    click(s.tool, -0.3)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(-0.05, 6)
  })

  it('typed 50 mm, pointer outward: the click commits +50 mm', () => {
    const s = clear()
    start(s.tool)
    move(s.tool, 0.4)
    type(s.tool, '50')
    click(s.tool, 0.4)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(0.05, 6)
  })

  it('an explicit minus fixes the sign for the click as it does for Enter', () => {
    const s = clear()
    start(s.tool)
    move(s.tool, 0.4)
    type(s.tool, '-50')
    click(s.tool, 0.4)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(-0.05, 6)
  })

  it('guard: nothing typed, the click commits the pointer depth', () => {
    const s = clear()
    start(s.tool)
    move(s.tool, -0.3)
    click(s.tool, -0.3)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(-0.3, 6)
  })

  it('a typed entry that is not a number (a lone minus) leaves the click on the pointer depth', () => {
    const s = clear()
    start(s.tool)
    move(s.tool, -0.3)
    type(s.tool, '-')
    click(s.tool, -0.3)
    expect(pushedAt(s)).toHaveLength(1)
    expect(pushedAt(s)[0]).toBeCloseTo(-0.3, 6)
  })
})

// ---------------------------------------------------------------- retype

describe('the retype window judges the typed depth before Enter, with the same verdict', () => {
  // After the 0.5 pocket the document holds the pocket: the kernel is asked
  // for the REMAINING distance from the moved face (typed minus committed),
  // and the 1 m plate has 0.5 m left, so the mock answers by that geometry.
  function retypeSetup(verdictFor?: (d: number) => unknown) {
    // Geometry: 1 m of plate before the commit; after it, 0.5 m is left.
    let left = 1
    const s = setup(verdictFor ?? ((d) => throughAt(left)(d)))
    const base = s.scene as unknown as Record<string, unknown>
    let gen = 1n
    const basePush = base.push_pull as (...args: unknown[]) => unknown
    Object.assign(base, {
      history_generation: vi.fn(() => gen),
      push_pull: vi.fn((...args: unknown[]) => {
        const r = basePush(...args)
        if (left === 1) left = 0.5 // the first push is the pocket
        gen += 1n
        return r
      }),
      scene_undo: vi.fn(() => {
        gen += 1n
        return { free: vi.fn() }
      }),
      scene_redo: vi.fn(() => {
        gen += 1n
        return { free: vi.fn() }
      }),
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

  it('after a pocket commit, typing a through depth shows the reason before Enter', () => {
    const s = retypeSetup()
    commitPocket(s)
    type(s.tool, '1')
    expect(s.tool.statusHint()).toBe(REASON)
    expect(asked(s).at(-1)).toBeCloseTo(-0.5, 6) // the rest of the way: typed 1 minus the 0.5 committed
  })

  it.each(['0.6', '0.8', '0.99'])('a retype that really commits (typed %s after the 0.5 pocket) is not blocked and Enter redoes it', (v) => {
    const s = retypeSetup()
    commitPocket(s)
    type(s.tool, v)
    expect(s.tool.statusHint()).not.toBe(REASON)
    expect(asked(s).at(-1)).toBeCloseTo(-(Number(v) - 0.5), 6)
    enter(s.tool)
    expect(s.scene.scene_undo).toHaveBeenCalledTimes(1)
    expect(pushedAt(s)).toHaveLength(2)
    expect(pushedAt(s)[1]).toBeCloseTo(-Number(v), 6)
    expect(s.onToast).not.toHaveBeenCalled()
  })

  it('Enter on a blocked retype changes nothing: no undo, no new push, no toast, the reason stays', () => {
    const s = retypeSetup()
    commitPocket(s)
    type(s.tool, '1')
    enter(s.tool)
    expect(s.scene.scene_undo).not.toHaveBeenCalled()
    expect(pushedAt(s)).toHaveLength(1)
    expect(s.onToast).not.toHaveBeenCalled()
    expect(s.tool.statusHint()).toBe(REASON)
  })

  it('backspacing the blocked entry to a pocket clears the reason, and Enter redoes the push at it', () => {
    const s = retypeSetup()
    commitPocket(s)
    type(s.tool, '1')
    s.tool.onKey({ key: 'Backspace' } as KeyboardEvent)
    type(s.tool, '0.4')
    expect(s.tool.statusHint()).not.toBe(REASON)
    enter(s.tool)
    expect(s.scene.scene_undo).toHaveBeenCalledTimes(1)
    expect(pushedAt(s)).toHaveLength(2)
    expect(pushedAt(s)[1]).toBeCloseTo(-0.4, 6)
    expect(s.onToast).not.toHaveBeenCalled()
  })

  it('a double-click repeats the last distance once: one push, and the phantom second click does nothing', () => {
    const s = retypeSetup(() => okVerdict())
    commitPocket(s)
    s.tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY) // first click of the double
    const handled = s.tool.onDoubleClick(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    expect(handled).toBe(true)
    expect(pushedAt(s)).toHaveLength(2)
    expect(pushedAt(s)[1]).toBeCloseTo(-0.5, 6)
    expect(s.onToast).not.toHaveBeenCalled()
  })
})
