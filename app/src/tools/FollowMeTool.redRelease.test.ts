/**
 * Follow Me: releasing while the start verdict is red (designer's ruling).
 *
 * Gated: `detached`, and `last-leg-short` on a FULL-LENGTH release only (a
 * drag that stops before the last corner still commits). A gated release
 * commits nothing, toasts nothing, adds no history entry, and leaves the red
 * outline and its reason in the status line. `corner-overhang` is NOT gated
 * (four known verdict gaps, see followMeCornerOracle.test.ts): a release on
 * it reaches the kernel as before. A typed length never goes through the gate:
 * the kernel toast stays the fallback for paths that skip the hover.
 *
 * These specs are written ahead of the gate; the ones that need it fail today.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { LineSegments2 } from 'three/examples/jsm/lines/LineSegments2.js'
import { FollowMeTool, cueColors } from './FollowMeTool'
import { refusalGuidance } from './followMeStart'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'

const on = (x: number, y = 0): Ray => ({ origin: [x, y, 5], direction: [0, 0, -1] })
const RAY = on(0)

const makeEdgePick = (sketch: bigint, edge: bigint) => ({ sketch: () => sketch, edge: () => edge, free: vi.fn() })
const makeRegionPick = (sketch: bigint, region: bigint) => ({ sketch: () => sketch, region: () => region, free: vi.fn() })

function colorsOfGroup(preview: THREE.Group): number[] {
  return preview.children.map((c) => ((c as THREE.Mesh).material as THREE.MeshBasicMaterial).color.getHex())
}
void LineSegments2

/** Every call that would build a solid, whatever the routing. */
function followCalls(scene: WasmScene): number {
  return Object.entries(scene as unknown as Record<string, unknown>)
    .filter(([k, v]) => k.startsWith('follow_me') && vi.isMockFunction(v))
    .reduce((n, [, v]) => n + (v as ReturnType<typeof vi.fn>).mock.calls.length, 0)
}

/** Closed 2 x 1 rectangle path on the ground; the profile plane/ring vary. */
function rectScene(plane: number[], ring: number[], commitError?: string): WasmScene {
  const EDGES = [1n, 2n, 3n, 4n]
  const C = [[0, 0, 0], [2, 0, 0], [2, 1, 0], [0, 1, 0]]
  const follow = () => {
    if (commitError !== undefined) throw new Error(commitError)
    return 77n
  }
  return {
    pick_sketch_edge: vi.fn(() => makeEdgePick(9n, 1n)),
    pick_face: vi.fn(() => undefined),
    pick_sketch_region: vi.fn(() => makeRegionPick(20n, 21n)),
    sketch_edge_island: vi.fn(() => 5n),
    sketch_island_edges: vi.fn(() => new BigUint64Array(EDGES)),
    sketch_curve_edges: vi.fn(() => new BigUint64Array([])),
    sketch_edge_endpoints: vi.fn((_s: bigint, e: bigint) => {
      const k = EDGES.indexOf(e)
      return new Float64Array([...C[k], ...C[(k + 1) % 4]])
    }),
    sketch_edge_curve: vi.fn(() => undefined),
    sketch_curve_geom: vi.fn(() => undefined),
    sketch_plane: vi.fn((s: bigint) => (s === 9n ? new Float64Array([0, 0, 0, 0, 0, 1]) : new Float64Array(plane))),
    region_boundary: vi.fn(() => new Float32Array(ring)),
    node_parent: vi.fn(() => undefined),
    follow_me_along_edges: vi.fn(follow),
    follow_me_around_face: vi.fn(follow),
  } as unknown as WasmScene
}

/** Open L (0,0,0) -> (10,0,0) -> (10,L,0); 2 x 2 profile on plane x = 0. */
function longLScene(lastLeg: number, commitError?: string): WasmScene {
  const endpoints: Record<string, number[]> = { '1': [0, 0, 0, 10, 0, 0], '2': [10, 0, 0, 10, lastLeg, 0] }
  const follow = () => {
    if (commitError !== undefined) throw new Error(commitError)
    return 77n
  }
  return {
    pick_sketch_edge: vi.fn(() => makeEdgePick(9n, 1n)),
    pick_face: vi.fn(() => undefined),
    pick_sketch_region: vi.fn(() => makeRegionPick(20n, 21n)),
    sketch_edge_island: vi.fn(() => 5n),
    sketch_island_edges: vi.fn(() => new BigUint64Array([1n, 2n])),
    sketch_curve_edges: vi.fn(() => new BigUint64Array([])),
    sketch_edge_endpoints: vi.fn((_s: bigint, e: bigint) => new Float64Array(endpoints[e.toString()])),
    sketch_edge_curve: vi.fn(() => undefined),
    sketch_curve_geom: vi.fn(() => undefined),
    sketch_plane: vi.fn((s: bigint) =>
      s === 20n ? new Float64Array([0, 0, 0, 1, 0, 0]) : new Float64Array([0, 0, 0, 0, 0, 1]),
    ),
    region_boundary: vi.fn(() => new Float32Array([0, -1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1])),
    node_parent: vi.fn(() => undefined),
    follow_me_along_edges: vi.fn(follow),
    follow_me_around_face: vi.fn(follow),
  } as unknown as WasmScene
}

function makeTool(scene: WasmScene) {
  const preview = new THREE.Group()
  const onCommit = vi.fn()
  const onToast = vi.fn()
  const tool = new FollowMeTool(scene, preview, onCommit, onToast, vi.fn(), [])
  return { tool, preview, onCommit, onToast }
}

// Plane x = 5 is square to the bottom/top edges but touches neither: detached.
const DETACHED_RING = [5, 0, 0, 5, 0.2, 0, 5, 0.2, 0.2]
const detachedScene = (err?: string) => rectScene([5, 0, 0, 1, 0, 0], DETACHED_RING, err)
// Plane x = 0 through corner (0,0,0), ring straddling it: corner-overhang.
const OVERHANG_RING = [0, -0.2, 0, 0, 0.2, 0, 0, 0.2, 0.2, 0, -0.2, 0.2]
const overhangScene = () => rectScene([0, 0, 0, 1, 0, 0], OVERHANG_RING)

const DETACHED_TEXT = refusalGuidance('detached')
const LAST_LEG_TEXT = refusalGuidance('last-leg-short')
const nothingHappened = (scene: WasmScene, onCommit: ReturnType<typeof vi.fn>, onToast: ReturnType<typeof vi.fn>) => {
  expect(followCalls(scene)).toBe(0)
  expect(onCommit).not.toHaveBeenCalled()
  expect(onToast).not.toHaveBeenCalled()
}

describe('FollowMeTool: a release on a red verdict (gate)', () => {
  it('(1) detached: press and release over the red profile commit nothing; the red line and reason stay', () => {
    const scene = detachedScene()
    const { tool, preview, onCommit, onToast } = makeTool(scene)
    tool.onPointerDown(null, RAY) // path
    tool.onPointerMove(null, RAY) // hover the profile
    expect(tool.statusHint()).toBe(DETACHED_TEXT)
    expect(colorsOfGroup(preview)).toContain(cueColors().blocked)

    tool.onPointerDown(null, RAY) // press
    tool.onPointerUp(null, RAY) // release
    nothingHappened(scene, onCommit, onToast)
    // The red verdict survives the swallowed release (reason text + outline).
    expect(tool.statusHint()).toBe(DETACHED_TEXT)
    expect(colorsOfGroup(preview)).toContain(cueColors().blocked)
  })

  it('(1b) detached: a drag that ends anywhere is gated too (the kernel refuses every stop)', () => {
    const scene = detachedScene()
    const { tool, onCommit, onToast } = makeTool(scene)
    tool.onPointerDown(null, RAY)
    tool.onPointerMove(null, RAY)
    tool.onPointerDown(null, RAY)
    tool.onPointerMove(null, on(1))
    tool.onPointerUp(null, on(1))
    nothingHappened(scene, onCommit, onToast)
    expect(tool.statusHint()).toBe(DETACHED_TEXT)
  })

  it('(2) last-leg-short: a full-length release (back at the seam, or at the path end) commits nothing', () => {
    for (const end of [RAY, on(10, 0.5)]) {
      const scene = longLScene(0.5)
      const { tool, preview, onCommit, onToast } = makeTool(scene)
      tool.onPointerDown(null, RAY) // path
      tool.onPointerMove(null, RAY) // hover: red
      expect(tool.statusHint()).toBe(LAST_LEG_TEXT)
      tool.onPointerDown(null, RAY) // arm
      tool.onPointerMove(null, end)
      tool.onPointerUp(null, end)
      nothingHappened(scene, onCommit, onToast)
      expect(tool.statusHint()).toBe(LAST_LEG_TEXT)
      expect(colorsOfGroup(preview)).toContain(cueColors().blocked)
    }
  })

  it('(3) last-leg-short: a drag that stops before the last corner still commits', () => {
    const scene = longLScene(0.5)
    const { tool, onCommit, onToast } = makeTool(scene)
    tool.onPointerDown(null, RAY)
    tool.onPointerMove(null, RAY)
    expect(tool.statusHint()).toBe(LAST_LEG_TEXT)
    tool.onPointerDown(null, RAY) // arm
    tool.onPointerMove(null, on(5))
    tool.onPointerUp(null, on(5))
    expect(scene.follow_me_along_edges).toHaveBeenCalledTimes(1)
    const stop = (scene.follow_me_along_edges as ReturnType<typeof vi.fn>).mock.calls[0].at(-2)
    expect(typeof stop === 'number' ? stop : 0).toBeLessThan(10.5)
    expect(onCommit).toHaveBeenCalledWith(77n)
    expect(onToast).not.toHaveBeenCalled()
  })

  it('(4) corner-overhang is NOT gated: a release on the red still reaches the kernel exactly as today', () => {
    // Guard form. The corner-overhang verdict has four known gaps against the
    // kernel (ids 109, 110, 113, 251 in followMeCornerOracle.test.ts), so the
    // gate stays off it. When a later fix closes them and the gate is turned
    // on, flip this spec to the swallowed-release form used by (1) and (2):
    // nothingHappened(...) and the red hint staying.
    const scene = overhangScene()
    const { tool, preview, onCommit, onToast } = makeTool(scene)
    tool.onPointerDown(null, RAY)
    tool.onPointerMove(null, RAY)
    expect(tool.statusHint()).toBe(refusalGuidance('corner-overhang'))
    expect(colorsOfGroup(preview)).toContain(cueColors().blocked)

    tool.onPointerDown(null, RAY) // arm
    tool.onPointerUp(null, RAY) // release: full sweep
    expect(scene.follow_me_along_edges).toHaveBeenCalledTimes(1)
    expect(onCommit).toHaveBeenCalledWith(77n)
    expect(onToast).not.toHaveBeenCalled()
  })

  it('(4b) corner-overhang: a typed length still goes to the kernel (fallback toast surface)', () => {
    const scene = rectScene([0, 0, 0, 1, 0, 0], OVERHANG_RING, 'PathTooTight')
    const { tool, onCommit, onToast } = makeTool(scene)
    tool.onPointerDown(null, RAY)
    tool.onPointerMove(null, RAY)
    for (const k of ['1', '.', '5']) tool.onKey({ key: k } as KeyboardEvent)
    tool.onKey({ key: 'Enter' } as KeyboardEvent)
    expect(scene.follow_me_along_edges).toHaveBeenCalledTimes(1)
    expect(onCommit).not.toHaveBeenCalled()
    expect(onToast).toHaveBeenCalledTimes(1)
  })

  it('(5) a typed length on a red detached profile still goes to the kernel, and its refusal toasts', () => {
    const scene = detachedScene('PathDetachedFromProfile')
    const { tool, onCommit, onToast } = makeTool(scene)
    tool.onPointerDown(null, RAY)
    tool.onPointerMove(null, RAY)
    expect(tool.statusHint()).toBe(DETACHED_TEXT)
    for (const k of ['1', '.', '5']) tool.onKey({ key: k } as KeyboardEvent)
    tool.onKey({ key: 'Enter' } as KeyboardEvent)
    expect(scene.follow_me_along_edges).toHaveBeenCalledTimes(1)
    expect(onCommit).not.toHaveBeenCalled()
    expect(onToast).toHaveBeenCalledTimes(1)
  })

  it('(5b) a typed length on a red last-leg-short profile still goes to the kernel', () => {
    const scene = longLScene(0.5)
    const { tool, onCommit } = makeTool(scene)
    tool.onPointerDown(null, RAY)
    tool.onPointerMove(null, RAY)
    for (const k of ['1', '2']) tool.onKey({ key: k } as KeyboardEvent) // past the 10.5 path: a full sweep
    tool.onKey({ key: 'Enter' } as KeyboardEvent)
    expect(scene.follow_me_along_edges).toHaveBeenCalledTimes(1)
    expect(onCommit).toHaveBeenCalledWith(77n)
  })

  it('(6) a tap with no hover is judged at the press: detached is gated without a prior pointer move', () => {
    const scene = detachedScene()
    const { tool, onCommit, onToast } = makeTool(scene)
    tool.onPointerDown(null, RAY) // path
    tool.onPointerDown(null, RAY) // press on the profile, never hovered
    tool.onPointerUp(null, RAY)
    nothingHappened(scene, onCommit, onToast)
  })

  it('(6b) a tap with no hover: last-leg-short full-length release is gated too', () => {
    const scene = longLScene(0.5)
    const { tool, onCommit, onToast } = makeTool(scene)
    tool.onPointerDown(null, RAY)
    tool.onPointerDown(null, RAY)
    tool.onPointerUp(null, RAY)
    nothingHappened(scene, onCommit, onToast)
  })

  it('(6c) a tap with no hover: a green placement still commits', () => {
    const scene = longLScene(1.5)
    const { tool, onCommit } = makeTool(scene)
    tool.onPointerDown(null, RAY)
    tool.onPointerDown(null, RAY)
    tool.onPointerUp(null, RAY)
    expect(scene.follow_me_along_edges).toHaveBeenCalledTimes(1)
    expect(onCommit).toHaveBeenCalledWith(77n)
  })

  it('(7) the reason text stays visible after the swallowed release, until the pointer leaves the region', () => {
    const scene = longLScene(0.5)
    const { tool } = makeTool(scene)
    tool.onPointerDown(null, RAY)
    tool.onPointerMove(null, RAY)
    tool.onPointerDown(null, RAY)
    tool.onPointerUp(null, RAY)
    expect(tool.statusHint()).toBe(LAST_LEG_TEXT)
    expect(tool.statusHint()).toMatch(/last leg/i)
    // The gate left the stage ready for another try: the profile stage.
    expect(tool.statusHint()).not.toMatch(/partial sweep, or type a length/i)
  })

  it('(8) a swallowed release clears the drag length readout', () => {
    for (const end of [RAY, on(10, 0.5)]) {
      const scene = longLScene(0.5)
      const onMeasurement = vi.fn()
      const tool = new FollowMeTool(scene, new THREE.Group(), vi.fn(), vi.fn(), onMeasurement, [])
      tool.onPointerDown(null, RAY) // path
      tool.onPointerMove(null, RAY)
      tool.onPointerDown(null, RAY) // arm
      tool.onPointerMove(null, on(5)) // the drag shows a length
      expect(onMeasurement.mock.calls.at(-1)?.[0]).not.toBe('')
      tool.onPointerMove(null, end)
      tool.onPointerUp(null, end) // full-length release: swallowed
      expect(followCalls(scene)).toBe(0)
      expect(onMeasurement.mock.calls.at(-1)?.[0]).toBe('')
    }
  })

  it('(8b) a swallowed detached release clears a typed length readout', () => {
    const scene = detachedScene()
    const onMeasurement = vi.fn()
    const tool = new FollowMeTool(scene, new THREE.Group(), vi.fn(), vi.fn(), onMeasurement, [])
    tool.onPointerDown(null, RAY)
    tool.onPointerMove(null, RAY)
    tool.onKey({ key: '1' } as KeyboardEvent) // typed but not entered: readout shows it
    expect(onMeasurement.mock.calls.at(-1)?.[0]).not.toBe('')
    tool.onPointerDown(null, RAY)
    tool.onPointerUp(null, RAY)
    expect(followCalls(scene)).toBe(0)
    expect(onMeasurement.mock.calls.at(-1)?.[0]).toBe('')
  })
})
