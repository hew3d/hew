import { describe, it, expect, vi } from 'vitest'
import {
  REFERENCE_EDGE_DWELL_MS,
  ReferenceEdgeTracker,
  edgeKey,
  parallelAngle,
  parallelSnap,
  referenceFrom,
  type DwellClock,
  type ReferenceEdge,
} from './referenceEdge'
import { resolveReferenceSnap } from './referenceLines'
import { WORLD_DRAWING_AXES } from './drawingAxes'
import type { Snap } from './types'

/** A clock whose timers run only when the test says how much time passed. */
function fakeClock(): DwellClock & { advance(ms: number): void } {
  let now = 0
  let timers: { at: number; fn: () => void; id: number }[] = []
  let next = 1
  return {
    setTimeout: (fn, ms) => {
      const id = next++
      timers.push({ at: now + ms, fn, id })
      return id
    },
    clearTimeout: (h) => {
      timers = timers.filter((t) => t.id !== h)
    },
    advance(ms) {
      now += ms
      const due = timers.filter((t) => t.at <= now)
      timers = timers.filter((t) => t.at > now)
      for (const t of due) t.fn()
    },
  }
}

const edgeSnap = (element: bigint, kind = 'on-edge'): Snap => ({
  x: 0, y: 0, z: 0, kind, object: 1n, element, elementKind: 'edge',
})

/** Edge 10 runs along x, edge 11 diagonally in the ground. */
const scene = {
  edge_endpoints: (_o: bigint, e: bigint): Float64Array | undefined =>
    e === 10n ? new Float64Array([0, 0, 0, 2, 0, 0]) : e === 11n ? new Float64Array([0, 0, 0, 1, 1, 0]) : undefined,
}

describe('ReferenceEdgeTracker', () => {
  it('coming back to the reference cancels the dwell started on another edge', () => {
    const clock = fakeClock()
    const tracker = new ReferenceEdgeTracker(vi.fn(), clock)
    tracker.observe(edgeSnap(10n), scene)
    clock.advance(REFERENCE_EDGE_DWELL_MS)
    tracker.observe(edgeSnap(11n), scene)
    clock.advance(500)
    tracker.observe(edgeSnap(10n), scene)
    clock.advance(2000)
    expect(tracker.current?.dir).toEqual([1, 0, 0])
  })

  it('an edge the gesture can never snap to is not caught, and one already caught is not shown', () => {
    const clock = fakeClock()
    const tracker = new ReferenceEdgeTracker(vi.fn(), clock)
    const usable = (d: readonly number[]) => Math.abs(d[0]) < 0.99
    const notAlongX = { referenceEdgeGesture: () => ({}), canSnapToEdge: usable }
    tracker.observe(edgeSnap(10n), scene, usable)
    clock.advance(REFERENCE_EDGE_DWELL_MS)
    expect(tracker.current).toBeNull()
    tracker.observe(edgeSnap(10n), scene)
    clock.advance(REFERENCE_EDGE_DWELL_MS)
    expect(tracker.shown({ referenceEdgeGesture: () => ({}) })).toBe(tracker.current)
    expect(tracker.shown(notAlongX)).toBeNull()
    expect(tracker.shown({ referenceEdgeGesture: () => null })).toBeNull()
  })

  it('an edge rested on for a second becomes the reference, not before', () => {
    const clock = fakeClock()
    const onChange = vi.fn()
    const tracker = new ReferenceEdgeTracker(onChange, clock)
    tracker.observe(edgeSnap(11n), scene)
    clock.advance(REFERENCE_EDGE_DWELL_MS - 1)
    expect(tracker.current).toBeNull()
    // More moves along the same edge keep the dwell running.
    tracker.observe(edgeSnap(11n, 'midpoint'), scene)
    clock.advance(1)
    expect(tracker.current?.dir[0]).toBeCloseTo(Math.SQRT1_2, 9)
    expect(tracker.current?.dir[1]).toBeCloseTo(Math.SQRT1_2, 9)
    expect(onChange).toHaveBeenCalledTimes(1)
  })

  it('leaving the edge before the second is up catches nothing', () => {
    const clock = fakeClock()
    const tracker = new ReferenceEdgeTracker(vi.fn(), clock)
    tracker.observe(edgeSnap(11n), scene)
    clock.advance(500)
    tracker.observe({ x: 0, y: 0, z: 0, kind: 'on-face' }, scene)
    clock.advance(2000)
    expect(tracker.current).toBeNull()
  })

  it('there is one reference: another edge replaces it, and clear drops it', () => {
    const clock = fakeClock()
    const onChange = vi.fn()
    const tracker = new ReferenceEdgeTracker(onChange, clock)
    tracker.observe(edgeSnap(10n), scene)
    clock.advance(REFERENCE_EDGE_DWELL_MS)
    expect(tracker.current?.dir).toEqual([1, 0, 0])
    tracker.observe(edgeSnap(11n), scene)
    clock.advance(REFERENCE_EDGE_DWELL_MS)
    expect(tracker.current?.dir[1]).toBeCloseTo(Math.SQRT1_2, 9)
    tracker.clear()
    expect(tracker.current).toBeNull()
    expect(onChange.mock.calls.map((c) => c[0] === null)).toEqual([false, false, true])
  })

  it('a corner names no edge, and a stale edge catches nothing', () => {
    expect(edgeKey(edgeSnap(10n, 'endpoint'))).toBeNull()
    const clock = fakeClock()
    const tracker = new ReferenceEdgeTracker(vi.fn(), clock)
    tracker.observe(edgeSnap(99n), scene)
    clock.advance(REFERENCE_EDGE_DWELL_MS)
    expect(tracker.current).toBeNull()
  })
})

describe('parallelSnap', () => {
  const ref = referenceFrom([0, 0, 0], [1, 1, 0]) as ReferenceEdge
  const anchor: [number, number, number] = [5, 0, 0]
  const tol = (): number => 0.05

  it('takes a cursor near the line through the anchor along the edge', () => {
    // Looking straight down at (6, 1.02): 2 cm off the line through (5,0,0).
    const s = parallelSnap(ref, anchor, { origin: [6, 1.02, 10], direction: [0, 0, -1] }, null, tol)
    expect(s?.kind).toBe('parallel')
    expect(s?.x).toBeCloseTo(6.01, 9)
    expect(s?.y).toBeCloseTo(1.01, 9)
    expect(s?.from).toEqual(anchor)
  })

  it('leaves a cursor far off, and yields to a real snap', () => {
    expect(parallelSnap(ref, anchor, { origin: [6, 1.5, 10], direction: [0, 0, -1] }, null, tol)).toBeNull()
    const corner: Snap = { x: 6, y: 1, z: 0, kind: 'endpoint' }
    expect(parallelSnap(ref, anchor, { origin: [6, 1, 10], direction: [0, 0, -1] }, corner, tol)).toBeNull()
  })
})

describe('parallelAngle', () => {
  const deg = Math.PI / 180
  const ref = referenceFrom([0, 0, 0], [1, 1, 0]) as ReferenceEdge

  it('snaps the sweep within 3° of parallel, either way along the edge', () => {
    // First arm along +x; parallel at 45° and at 225° (-135°).
    expect(parallelAngle(43 * deg, [1, 0, 0], [0, 0, 1], ref)).toBeCloseTo(45 * deg, 9)
    expect(parallelAngle(-133 * deg, [1, 0, 0], [0, 0, 1], ref)).toBeCloseTo(-135 * deg, 9)
    expect(parallelAngle(40 * deg, [1, 0, 0], [0, 0, 1], ref)).toBeNull()
  })

  it('an edge along the axis has no direction to snap to', () => {
    const up = referenceFrom([0, 0, 0], [0, 0, 1]) as ReferenceEdge
    expect(parallelAngle(0, [1, 0, 0], [0, 0, 1], up)).toBeNull()
  })
})

describe('the draw tools\' reference lines with a reference edge', () => {
  const plane = { origin: [0, 0, 0] as [number, number, number], normal: [0, 0, 1] as [number, number, number], u: [1, 0, 0] as [number, number, number], v: [0, 1, 0] as [number, number, number] }
  const base = {
    snap: null, plane, anchor: [1, 0, 0] as [number, number, number], lockDir: null,
    frame: () => WORLD_DRAWING_AXES, points: [], tolerance: () => 0.05,
  }
  const diag: [number, number, number] = [Math.SQRT1_2, Math.SQRT1_2, 0]

  it('offers the line along the edge through the anchor', () => {
    const hit = resolveReferenceSnap({ ...base, cursor: [2, 1.02, 0], edge: diag })
    expect(hit?.snap.kind).toBe('parallel')
    expect(hit?.point[0]).toBeCloseTo(2.01, 9)
    expect(hit?.point[1]).toBeCloseTo(1.01, 9)
  })

  it('and the line square to it in the plane', () => {
    const hit = resolveReferenceSnap({ ...base, cursor: [0, 1.02, 0], edge: diag })
    expect(hit?.snap.kind).toBe('perpendicular')
  })

  it('an edge standing square to the plane offers nothing; without one nothing changes', () => {
    expect(resolveReferenceSnap({ ...base, cursor: [2, 1.02, 0], edge: [0, 0, 1] })).toBeNull()
    expect(resolveReferenceSnap({ ...base, cursor: [2, 1.02, 0] })).toBeNull()
  })
})

describe('parallelSnap limits', () => {
  const ref = referenceFrom([0, 0, 0], [1, 0, 0])!
  const wide = () => 10

  it('offers nothing when the line is seen end-on, near or exact', () => {
    for (const y of [0, 0.01]) {
      const ray = { origin: [-10, y, 0] as [number, number, number], direction: [1, 0, 0] as [number, number, number] }
      expect(parallelSnap(ref, [0, 0, 0], ray, null, wide)).toBeNull()
    }
  })

  it('offers nothing when the line would leave the plane the gesture is held to', () => {
    const ray = { origin: [2, 0, 5] as [number, number, number], direction: [0, 0, -1] as [number, number, number] }
    expect(parallelSnap(ref, [0, 0, 0], ray, null, wide, [1, 0, 0])).toBeNull()
    expect(parallelSnap(ref, [0, 0, 0], ray, null, wide, [0, 0, 1])).toMatchObject({ kind: 'parallel', x: 2 })
  })
})
