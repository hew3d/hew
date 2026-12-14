/**
 * S37 oracle: the END-ON lock red state for the Tape Measure tool (real
 * kernel, real SnapService, real camera). Surface `Tape Measure:blocked`.
 *
 * Before the fix the blue/green/red lock of a measurement (ArrowUp etc. after the
 * first click) never reached the kernel: Tape projected the free snap onto the
 * lock itself (`_measurePoint`), and over empty space took the station from
 * the pick ray (`stationOnAxisFromRay`). With the lock pointing at the
 * viewer the ray carries no station: the result is a far, camera-dependent,
 * clamped length (driven: "~22.102 m"), and a click silently creates a line
 * guide and a point guide there. The approved replacement is the same red
 * state Line and Move have: the blocked state before the click (reason in
 * status and cursor hint, blocked color, no distance in the readout), a click
 * that does nothing (no guide, no history, no toast, the measurement stays
 * open), a typed distance that still commits along the lock, and a hovered
 * reference that is read at its own station and is not red.
 *
 * THE PREDICATE (round 8, ruling ultra-7fa8d4aa item 3): Tape has NO band of
 * its own. Blocked means the SHARED predicate, the same test as Line, Move
 * and Scale: while a lock is held in the measure stage, the kernel answered
 * the anchor itself (an `on-axis` snap, no source, no `projectedFrom`)
 * because the pointer cannot choose a station along the lock, and the pick
 * ray is not over the anchor. That holds in every projection:
 *   - a parallel view looking exactly along the lock (and the app's own Top
 *     view tilted 0.001 rad, which the kernel counts as end-on): blocked, also
 *     over empty space in a Front/Right view where the click used to be
 *     silently ignored,
 *   - perspective cases 4 (the eye within 1/1000 of the anchor distance from
 *     the lock line) and 5 (no lock point in front of the eye): blocked,
 *   - anywhere the kernel returns a real point (1 degree off end-on, an
 *     oblique view, a side lock, perspective with a lock point in front):
 *     NOT blocked; the click commits the kernel's point, which Tape's reach
 *     clamp limits.
 * A reference under the cursor comes back with another snap kind and its own
 * station: never blocked. A typed distance still commits along the lock.
 * For the shared predicate to see the lock, Tape sends the anchor and the
 * lock to the kernel while the lock is held (its `snapConstraint`; the rig
 * resolves through it).
 *
 * GUARD cases pass on the unfixed code. Assumed API: see endOnScaleTape.kit.ts.
 */

import { beforeAll, describe, expect, it } from 'vitest'
import { Scene } from '../wasm/pkg/wasm_api.js'
import { TapeMeasureTool } from './TapeMeasureTool'
import { cueColors } from './FollowMeTool'
import {
  END_ON_REASON, TAPE_VIEWS, hasColor, initKernel, key, makeBox, makeCamera, makeRig,
  type CamKind, type Rig, type TapeView, type V3,
} from './endOnScaleTape.kit'
import {
  CASE4, CASE5, FRONT, PERP_RAY, REF_STATION, makeAnchorBox, makePerspectiveRig, makeRefBox, rayTo, refCorner, worldPerPixel,
} from './endOnPerspective.kit'

beforeAll(initKernel)

interface Run {
  rig: Rig
  tool: TapeMeasureTool
  readouts: string[]
  guideCreated: number[]
  hover: (w: V3) => void
  down: (w: V3) => void
}

const reasonOf = (tool: TapeMeasureTool): string | null =>
  (tool as unknown as { blockedReason?: () => string | null }).blockedReason?.() ?? null

interface Setup {
  kind: CamKind
  camera: () => ReturnType<typeof makeCamera>
  p0: V3
  arrow?: string
  box?: boolean
}

function start(s: Setup): Run {
  const rig = makeRig(s.kind, s.camera())
  makeBox(rig.scene, 0, 0, 1, 1, 0.5) // box A
  if (s.box) makeBox(rig.scene, 2, 1, 3, 2, 1)
  const readouts: string[] = []
  const guideCreated: number[] = []
  const tool = new TapeMeasureTool(
    rig.scene as never, rig.preview, () => { guideCreated.push(1) }, (m: string) => rig.toasts.push(m), (m: string) => readouts.push(m),
  )
  const hover = (w: V3): void => {
    const { snap, ray } = rig.resolveAt(tool, w)
    tool.onPointerMove(snap, ray)
  }
  const down = (w: V3): void => {
    const { snap, ray } = rig.resolveAt(tool, w)
    tool.onPointerDown(snap, ray)
  }
  hover(s.p0)
  down(s.p0)
  if (s.arrow) key(tool, s.arrow)
  return { rig, tool, readouts, guideCreated, hover, down }
}

const startView = (v: TapeView, arrow: string | undefined, box = false): Run =>
  start({ kind: v.kind, camera: v.camera, p0: v.p0, arrow, box })

const guides = (r: Run): number => r.rig.scene.guide_ids().length

/** Every number in every guide's geometry. */
function guideNumbers(r: Run): number[] {
  return Array.from(r.rig.scene.guide_ids()).flatMap((id) => Array.from(r.rig.scene.guide_geometry(id) ?? []))
}

describe.each(TAPE_VIEWS)('Tape Measure, end-on lock: $name', (view) => {
  it('sanity: the first click starts a measurement and the arrow key locks it', () => {
    const r = startView(view, view.endOnKey)
    expect(r.tool.capturingInput()).toBe(true)
    expect(r.tool.statusHint()).toMatch(/lock/i)
    r.rig.free()
  })

  it('empty space: the blocked state is set (reason, status hint, cursor hint, blocked color, no distance shown)', () => {
    const r = startView(view, view.endOnKey)
    r.hover(view.empty)
    r.hover(view.empty)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    expect(r.tool.statusHint()).toContain(END_ON_REASON)
    expect(r.tool.hoverHint?.() ?? '').toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(true)
    // The camera-dependent length ("~22.102 m") must not be shown as a measurement.
    expect(r.readouts[r.readouts.length - 1] ?? '').not.toMatch(/\d/)
    r.rig.free()
  })

  it('empty space: the click does nothing - no guide, no history entry, no toast, the measurement stays open', () => {
    const r = startView(view, view.endOnKey)
    r.hover(view.empty)
    r.hover(view.empty)
    const depth = r.rig.scene.undo_depth()
    const hash = r.rig.scene.state_hash()
    r.down(view.empty)
    expect(guides(r)).toBe(0) // before the fix: 2 (a line guide and a point guide at the clamped station)
    expect(r.guideCreated).toHaveLength(0)
    expect(r.rig.toasts).toEqual([])
    expect(r.rig.scene.undo_depth()).toBe(depth)
    expect(r.rig.scene.state_hash()).toBe(hash)
    expect(r.tool.capturingInput()).toBe(true) // before the fix: false (the click ended the measurement)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    r.rig.free()
  })

  it('GUARD empty space: a typed distance still commits along the lock (a line guide and a point guide)', () => {
    const r = startView(view, view.endOnKey)
    r.hover(view.empty)
    r.hover(view.empty)
    key(r.tool, '5')
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    expect(guides(r)).toBe(2)
    expect(guideNumbers(r).some((n) => Math.abs(n - (view.p0[view.axis] + 5)) < 1e-9)).toBe(true)
    r.rig.free()
  })

  it.each([
    ['endpoint', 'refPoint' as const],
  ])('GUARD reference hover (%s): NOT blocked, and the click reads the reference at its own station', (_n, which) => {
    const r = startView(view, view.endOnKey, true)
    const at = view[which]
    r.hover(at)
    r.hover(at)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(r.tool.hoverHint?.() ?? '').not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    const d = view.refStation - view.p0[view.axis]
    expect(r.readouts[r.readouts.length - 1]).toMatch(new RegExp(`(^|[^\\d.])${d}(\\.0+)? ?m`))
    r.down(at)
    expect(r.rig.toasts).toEqual([])
    expect(r.tool.capturingInput()).toBe(false) // the measurement ended at the reference
    expect(r.readouts[r.readouts.length - 1]).toMatch(new RegExp(`(^|[^\\d.])${d}(\\.0+)? ?m`))
    r.rig.free()
  })
})

/** Over empty space in a side view the ground is edge-on and the kernel answers no snap at all, so the
 *  guards that need a cursor point on empty space run in the Top view, where the ground answers. */
describe('Tape Measure, Top view, locks and no lock', () => {
  const view = TAPE_VIEWS[0]

  it('GUARD non-end-on lock: NOT blocked, and the click commits along the lock to the cursor', () => {
    const r = startView(view, view.sideKey)
    r.hover(view.empty)
    r.hover(view.empty)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.down(view.empty)
    expect(r.rig.toasts).toEqual([])
    expect(r.tool.capturingInput()).toBe(false)
    expect(guides(r)).toBe(2)
    expect(guideNumbers(r).some((n) => Math.abs(n - view.empty[view.sideAxis]) < 0.01)).toBe(true)
    r.rig.free()
  })

  it('GUARD no lock: NOT blocked, and the click ends the measurement at the cursor', () => {
    const r = startView(view, undefined)
    r.hover(view.empty)
    r.hover(view.empty)
    expect(reasonOf(r.tool)).toBeNull()
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.down(view.empty)
    expect(r.rig.toasts).toEqual([])
    expect(r.tool.capturingInput()).toBe(false)
    r.rig.free()
  })

  it('release and relock: Down releases the lock (not blocked), the same key locks it again (blocked)', () => {
    const r = startView(view, view.endOnKey)
    r.hover(view.empty)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    key(r.tool, view.endOnKey) // same key again releases
    r.hover(view.empty)
    expect(reasonOf(r.tool)).toBeNull()
    key(r.tool, view.endOnKey)
    r.hover(view.empty)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    r.rig.free()
  })
})

describe('Tape Measure, the predicate off the exact views (Top lock, blue)', () => {
  const P0: V3 = [-1, 0.6, 0]
  const EMPTY: V3 = [1.5, 1.8, 0]

  it('a parallel view tilted 0.001 rad (the driven Top view, "~22.102 m", end-on for the kernel): blocked, the click does nothing', () => {
    const r = start({ kind: 'parallel', camera: () => makeCamera('parallel', [0, -0.05, 50], [0, 1, 0]), p0: P0, arrow: 'ArrowUp' })
    r.hover(EMPTY)
    r.hover(EMPTY)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    r.down(EMPTY)
    expect(guides(r)).toBe(0)
    expect(r.rig.toasts).toEqual([])
    expect(r.tool.capturingInput()).toBe(true)
    r.rig.free()
  })

  it('GUARD a parallel view tilted 1 degree: NOT blocked (the kernel returns a real point; the reach clamp limits it), the click commits and the measurement ends', () => {
    const tilt = Math.tan((1 * Math.PI) / 180) * 50
    const r = start({ kind: 'parallel', camera: () => makeCamera('parallel', [0, -tilt, 50], [0, 1, 0]), p0: P0, arrow: 'ArrowUp' })
    r.hover(EMPTY)
    r.hover(EMPTY)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.down(EMPTY)
    expect(r.rig.toasts).toEqual([])
    expect(r.tool.capturingInput()).toBe(false)
    r.rig.free()
  })

  it('GUARD a parallel view 45 degrees to the lock: NOT blocked, the click commits', () => {
    const r = start({ kind: 'parallel', camera: () => makeCamera('parallel', [0, -35, 35], [0, 0, 1]), p0: P0, arrow: 'ArrowUp' })
    r.hover(EMPTY)
    r.hover(EMPTY)
    expect(reasonOf(r.tool)).toBeNull()
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.down(EMPTY)
    expect(r.rig.toasts).toEqual([])
    expect(r.tool.capturingInput()).toBe(false)
    r.rig.free()
  })

  it('PERSPECTIVE, camera straight above, cursor 41 degrees off the lock, on the far side of the vanishing point: BLOCKED (the ray\'s closest approach to the lock line is behind the eye, so the kernel answers the anchor)', () => {
    const far: V3 = [2.5, 2.4, 0]
    const r = start({ kind: 'perspective', camera: () => makeCamera('perspective', [0, 0, 4], [0, 1, 0]), p0: P0, arrow: 'ArrowUp' })
    r.hover(far)
    r.hover(far)
    const { snap } = r.rig.resolveAt(r.tool, far)
    expect([snap?.x, snap?.y, snap?.z]).toEqual(P0)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    expect(r.tool.statusHint()).toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(true)
    r.rig.free()
  })

  it('MIRROR PERSPECTIVE, same camera and start, cursor on the lock line\'s side of the vanishing point (closest approach in front of the eye): NOT blocked, the snap is a point on the lock line in front of the eye, not the anchor', () => {
    const near: V3 = [-1.5, 0.6, 0]
    const r = start({ kind: 'perspective', camera: () => makeCamera('perspective', [0, 0, 4], [0, 1, 0]), p0: P0, arrow: 'ArrowUp' })
    r.hover(near)
    r.hover(near)
    const { snap } = r.rig.resolveAt(r.tool, near)
    expect(snap).not.toBeNull()
    expect(snap?.x).toBeCloseTo(P0[0], 6)
    expect(snap?.y).toBeCloseTo(P0[1], 6)
    expect(snap?.z).not.toBeCloseTo(P0[2], 3) // not the anchor
    expect(snap?.z as number).toBeLessThan(4) // in front of the eye (it looks down -Z)
    expect(reasonOf(r.tool)).toBeNull()
    expect(r.tool.statusHint()).not.toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    r.down(near)
    expect(r.rig.toasts).toEqual([])
    expect(r.tool.capturingInput()).toBe(false)
    expect(guides(r)).toBe(2)
    r.rig.free()
  })

  it('GUARD a face of other geometry under the end-on lock: NOT blocked, read at the face height', () => {
    const r = start({ kind: 'parallel', camera: () => makeCamera('parallel', [0, 0, 50], [0, 1, 0]), p0: P0, arrow: 'ArrowUp', box: true })
    const face: V3 = [2.5, 1.5, 1]
    r.hover(face)
    r.hover(face)
    expect(reasonOf(r.tool)).toBeNull()
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    expect(r.readouts[r.readouts.length - 1]).toMatch(/(^|[^\d.])1(\.0+)? ?m/)
    r.rig.free()
  })
})

/** Perspective, the two geometries where the kernel answers the anchor (the shared predicate holds), and the
 *  one where the lock gives a point in front of the eye. Rig: endOnPerspective.kit.ts. */
describe.each([CASE4, CASE5])('Tape Measure, perspective, lock answered by the anchor: $name', (c) => {
  function pstart(opts: { ref?: boolean } = {}) {
    const scene = new Scene()
    const rig = makePerspectiveRig(scene)
    makeAnchorBox(scene, c)
    if (opts.ref) makeRefBox(scene, c)
    const readouts: string[] = []
    const guideCreated: number[] = []
    const tool = new TapeMeasureTool(
      scene as never, rig.preview, () => { guideCreated.push(1) }, (m: string) => rig.toasts.push(m), (m: string) => readouts.push(m),
    )
    ;(tool as unknown as { updateCamera?: (c: unknown) => void }).updateCamera?.(rig.cam)
    tool.updateDiskScale?.(rig.cam, worldPerPixel)
    const hover = (r = PERP_RAY): void => { const x = rig.resolve(tool, r); tool.onPointerMove(x.snap, x.ray) }
    const down = (r = PERP_RAY): void => { const x = rig.resolve(tool, r); tool.onPointerDown(x.snap, x.ray) }
    hover(rayTo(c.anchor))
    down(rayTo(c.anchor))
    key(tool, 'ArrowLeft') // the green lock, through the anchor
    return { scene, rig, tool, readouts, guideCreated, hover, down }
  }

  it('the blocked state is set (reason, status hint, cursor hint, blocked color, no distance shown)', () => {
    const r = pstart()
    r.hover()
    r.hover()
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    expect(r.tool.statusHint()).toContain(END_ON_REASON)
    expect(r.tool.hoverHint?.() ?? '').toContain(END_ON_REASON)
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(true)
    expect(r.readouts[r.readouts.length - 1] ?? '').not.toMatch(/\d/)
    r.rig.free()
  })

  it('the click does nothing: no guide, no toast, no history entry, the measurement stays open and blocked', () => {
    const r = pstart()
    r.hover()
    r.hover()
    const depth = r.scene.undo_depth()
    const hash = r.scene.state_hash()
    r.down()
    expect(r.scene.guide_ids().length).toBe(0)
    expect(r.guideCreated).toHaveLength(0)
    expect(r.rig.toasts).toEqual([])
    expect(r.scene.undo_depth()).toBe(depth)
    expect(r.scene.state_hash()).toBe(hash)
    expect(r.tool.capturingInput()).toBe(true)
    expect(reasonOf(r.tool)).toBe(END_ON_REASON)
    r.rig.free()
  })

  it('GUARD a typed distance still commits along the lock (a line guide and a point guide)', () => {
    const r = pstart()
    r.hover()
    r.hover()
    for (const ch of '5') key(r.tool, ch)
    key(r.tool, 'Enter')
    expect(r.rig.toasts).toEqual([])
    expect(r.scene.guide_ids().length).toBe(2)
    const nums = Array.from(r.scene.guide_ids()).flatMap((id) => Array.from(r.scene.guide_geometry(id) ?? []))
    expect(nums.some((n) => Math.abs(n - (c.anchor[1] + 5)) < 1e-9)).toBe(true)
    r.rig.free()
  })

  it('GUARD hovering a reference (a corner of other geometry): NOT red, and the click reads its station', () => {
    const r = pstart({ ref: true })
    const ray = rayTo(refCorner(c))
    r.hover(ray)
    r.hover(ray)
    expect(reasonOf(r.tool)).toBeNull()
    expect(hasColor(r.rig.preview, cueColors().blocked)).toBe(false)
    const d = REF_STATION - c.anchor[1]
    expect(r.readouts[r.readouts.length - 1]).toMatch(new RegExp(`(^|[^\\d.])${Math.abs(d)}(\\.0+)? ?m`))
    r.down(ray)
    expect(r.rig.toasts).toEqual([])
    expect(r.tool.capturingInput()).toBe(false)
    r.rig.free()
  })
})

describe('Tape Measure, perspective, the lock gives a point in front of the eye', () => {
  it('NOT blocked, and the click commits the kernel\'s lock point (the kernel answers a real point on the lock line, so the edge-on ground is not an obstacle)', () => {
    const c = FRONT
    const scene = new Scene()
    const rig = makePerspectiveRig(scene)
    makeAnchorBox(scene, c)
    const tool = new TapeMeasureTool(scene as never, rig.preview, () => {}, (m: string) => rig.toasts.push(m), () => {})
    ;(tool as unknown as { updateCamera?: (c: unknown) => void }).updateCamera?.(rig.cam)
    tool.updateDiskScale?.(rig.cam, worldPerPixel)
    const go = (down: boolean, r = PERP_RAY): void => { const x = rig.resolve(tool, r); down ? tool.onPointerDown(x.snap, x.ray) : tool.onPointerMove(x.snap, x.ray) }
    go(false, rayTo(c.anchor))
    go(true, rayTo(c.anchor))
    key(tool, 'ArrowLeft')
    go(false)
    go(false)
    expect(reasonOf(tool)).toBeNull()
    expect(hasColor(rig.preview, cueColors().blocked)).toBe(false)
    go(true)
    expect(rig.toasts).toEqual([])
    expect(tool.capturingInput()).toBe(false)
    rig.free()
  })
})
