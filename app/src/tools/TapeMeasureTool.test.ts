/**
 * TapeMeasureTool unit tests — fake-WasmScene pattern like ArcTool.test.ts.
 * Focused on first-click mode selection: an edge snap (world Object OR
 * committed sketch edge) enters parallel-guide mode and commits
 * `add_guide_line`; anything else falls to measure mode.
 */
import { describe, it, expect, vi, beforeAll, afterAll } from 'vitest'
import * as THREE from 'three'
import { TapeMeasureTool } from './TapeMeasureTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { axisColorForDirection, axisColorsForTheme } from '../viewport/axisColors'
import { getResolvedTheme } from '../settings/theme'
import { GUIDE_COLOR } from '../viewport/guideColors'
import { AXIS_ALONG_EDGE_COS } from './tapeOffset'
import { MAKING_TOL } from './tolerance'
import { formatLength, setLengthUnit, getLengthUnit, setPrecision, DEFAULT_PRECISION } from '../settings/units'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }

/** Reach into the tool's private preview-segment fields — the most direct,
 *  least-fragile way to identify which LineSegments is the long guide-
 *  preview line vs. the short offset connector (WP-6), rather than
 *  discriminating them by geometry length/position heuristics. `private` is
 *  a compile-time-only restriction, so this cast is safe at runtime. */
function previewInternals(tool: TapeMeasureTool): {
  previewLine: THREE.LineSegments | null
  previewConnector: THREE.LineSegments | null
} {
  return tool as unknown as { previewLine: THREE.LineSegments | null; previewConnector: THREE.LineSegments | null }
}

/** The color TapeMeasureTool's own axis-color rule would assign a
 *  direction, computed the same way (not hardcoded) so this file doesn't
 *  depend on which theme resolves in the vitest environment — mirrors
 *  LineTool.axisPreview.test.ts's `expectedAxisColorHex` idiom. */
function expectedPreviewColorHex(direction: readonly [number, number, number]): number {
  const match = axisColorForDirection(direction, AXIS_ALONG_EDGE_COS, axisColorsForTheme(getResolvedTheme()))
  const color = match?.color ?? GUIDE_COLOR
  return new THREE.LineBasicMaterial({ color }).color.getHex()
}

function makeSnap(overrides: Partial<Snap> = {}): Snap {
  return { x: 0, y: 0, z: 0, kind: 'ground', ...overrides }
}

function makeWasmScene() {
  let gen = 7n
  const guideLines: number[][] = []
  const guidePoints: number[][] = []
  const scene = {
    // Both endpoint queries return a unit-X edge from (0,0,0) to (2,0,0).
    edge_endpoints: vi.fn((_o: bigint, _e: bigint) => new Float64Array([0, 0, 0, 2, 0, 0])),
    sketch_edge_endpoints: vi.fn((_s: bigint, _e: bigint) => new Float64Array([0, 0, 0, 2, 0, 0])),
    // In-instance variants return a DIFFERENT (pose-mapped) direction than
    // their plain counterparts above, so tests can tell which path resolved
    // an edge from just the committed guide's direction.
    edge_endpoints_in_instance: vi.fn((_i: bigint, _o: bigint, _e: bigint) => new Float64Array([0, 0, 0, 0, 2, 0])),
    sketch_edge_endpoints_in_instance: vi.fn((_i: bigint, _s: bigint, _e: bigint) => new Float64Array([0, 0, 0, 0, 0, 2])),
    history_generation: vi.fn(() => gen),
    scene_undo: vi.fn(() => ({ free() { /* no-op */ } })),
    add_guide_line: vi.fn((ox: number, oy: number, oz: number, dx: number, dy: number, dz: number) => {
      guideLines.push([ox, oy, oz, dx, dy, dz])
      gen += 1n // a guide is one recorded history step
    }),
    add_guide_point: vi.fn((x: number, y: number, z: number) => {
      guidePoints.push([x, y, z])
      gen += 1n
    }),
    // No committed sketches under the cursor in these fixtures (plane-lock /
    // sketch-hover-adopt is covered separately in TapeMeasureTool.plane.test.ts).
    pick_sketch: vi.fn(() => undefined),
    sketch_plane: vi.fn(() => undefined),
    rescale_document: vi.fn(),
    rescale_session: vi.fn(),
    // No face under the cursor in these fixtures (WP-4's offset-plane
    // face-pick fallback is covered separately in TapeMeasureTool.plane.test.ts).
    pick_face: vi.fn(() => undefined),
    // World-identity drawing axes (WP-6's preview axis-color rule reads this
    // via getDrawingAxes on every preview rebuild) — a moved frame is
    // covered separately in TapeMeasureTool.plane.test.ts / the axis-color
    // tests below.
    axes: vi.fn(() => new Float64Array([0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1])),
  }
  return { scene: scene as unknown as WasmScene, guideLines, guidePoints }
}

function makeTool(
  scene: WasmScene,
  opts: { measureOnly?: boolean; onGesturePoint?: (points: readonly [number, number, number][]) => void } = {},
) {
  const onGuideCreated = vi.fn()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const onRescaleArmed = vi.fn()
  const onRescaleApplied = vi.fn()
  const tool = new TapeMeasureTool(
    scene,
    new THREE.Group(),
    onGuideCreated,
    onToast,
    onMeasurement,
    onRescaleArmed,
    onRescaleApplied,
    opts.measureOnly ?? false,
    opts.onGesturePoint,
  )
  return { tool, onGuideCreated, onToast, onMeasurement, onRescaleArmed, onRescaleApplied }
}

/** Feed a plain digit/decimal string then Enter into the tool's VCB. */
const typeAndEnter = (tool: TapeMeasureTool, buf: string): void => {
  const key = (k: string) => ({ key: k, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent
  for (const ch of buf) tool.onKey(key(ch))
  tool.onKey(key('Enter'))
}

/** Feed one raw key event to the tool's `onKey` — the idle-recall tests
 *  below press keys one at a time rather than always ending in Enter. */
const pressKey = (tool: TapeMeasureTool, k: string): void => {
  tool.onKey({ key: k, preventDefault: () => { /* no-op */ } } as unknown as KeyboardEvent)
}

describe('TapeMeasureTool — parallel-guide mode entry', () => {
  it('an object-edge snap enters parallel mode and commits a guide line', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY) // pull sideways
    tool.onPointerDown(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY) // commit

    expect(guideLines.length).toBe(1)
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
    // Direction is the edge direction (+X).
    const [, , , dx, dy, dz] = guideLines[0]
    expect([dx, dy, dz]).toEqual([1, 0, 0])
  })

  it('a SKETCH-edge snap enters parallel mode too (a rectangle sketch edge is the common case)', () => {
    const { scene, guideLines, guidePoints } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'sketch-edge', sketch: 42n, element: 5n }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY)

    expect(guideLines.length).toBe(1)
    expect(guidePoints.length).toBe(0) // NOT the old bug: no stray guide point
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
    const wasm = scene as unknown as { sketch_edge_endpoints: ReturnType<typeof vi.fn> }
    expect(wasm.sketch_edge_endpoints).toHaveBeenCalledWith(42n, 5n)
    const [, , , dx, dy, dz] = guideLines[0]
    expect([dx, dy, dz]).toEqual([1, 0, 0])
  })

  it('a consumed/stale sketch edge (endpoints undefined) falls back to measure mode', () => {
    const { scene, guideLines, guidePoints } = makeWasmScene()
    ;(scene as unknown as { sketch_edge_endpoints: ReturnType<typeof vi.fn> })
      .sketch_edge_endpoints.mockReturnValue(undefined)
    const { tool } = makeTool(scene)

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'sketch-edge', sketch: 42n, element: 5n }),
      RAY,
    )
    // Second click in empty space: measure mode drops a guide point AND
    // (WP-7 item 3) a guide line through the two measured points.
    tool.onPointerDown(makeSnap({ x: 3, y: 3, z: 0, kind: 'ground' }), RAY)

    expect(guideLines.length).toBe(1)
    expect(guidePoints.length).toBe(1)
  })

  // component-edit-parity.md phase A2: guides stay world-space in v1 by
  // design (the module doc's OUT-OF-SCOPE note) — `edge_endpoints` still
  // only resolves live world Objects, so a component member's edge (which
  // reports `undefined` here, exactly like the K1 fix made `sketch_edge_
  // endpoints` do for a def-owned sketch edge above) continues to degrade
  // to measure mode instead of a misplaced or crashing guide. `setEditContext`
  // is exercised too — it changes nothing about this fallback, on purpose.
  it('a member OBJECT edge (endpoints undefined) falls back to measure mode, even inside its own instance context', () => {
    const { scene, guideLines, guidePoints } = makeWasmScene()
    ;(scene as unknown as { edge_endpoints: ReturnType<typeof vi.fn> })
      .edge_endpoints.mockReturnValue(undefined)
    const { tool } = makeTool(scene)
    tool.setEditContext({ kind: 'instance', id: 42n, component: 5n })

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    tool.onPointerDown(makeSnap({ x: 3, y: 3, z: 0, kind: 'ground' }), RAY)

    // WP-7 item 3: the empty-space commit also drops a guide line.
    expect(guideLines.length).toBe(1)
    expect(guidePoints.length).toBe(1)
  })

  it('a plain ground click (no edge provenance) stays in measure mode', () => {
    const { scene, guideLines, guidePoints } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 1, y: 1, z: 0, kind: 'ground' }), RAY)
    tool.onPointerDown(makeSnap({ x: 3, y: 3, z: 0, kind: 'ground' }), RAY)

    // WP-7 item 3: the empty-space commit also drops a guide line.
    expect(guideLines.length).toBe(1)
    expect(guidePoints.length).toBe(1)
  })
})

describe('TapeMeasureTool — component-instance and group member edges', () => {
  it('an instanced solid-edge snap (object+element+instance) enters parallel mode via the pose-mapped in-instance lookup', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)

    tool.onPointerDown(
      makeSnap({
        x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge',
        object: 7n, element: 3n, instance: 99n,
      }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 1, y: 0, z: 0.5 }), RAY) // pull sideways (edge runs +Y here)
    tool.onPointerDown(makeSnap({ x: 1, y: 0, z: 0.5 }), RAY) // commit

    const wasm = scene as unknown as {
      edge_endpoints_in_instance: ReturnType<typeof vi.fn>
      edge_endpoints: ReturnType<typeof vi.fn>
    }
    expect(wasm.edge_endpoints_in_instance).toHaveBeenCalledWith(99n, 7n, 3n)
    expect(wasm.edge_endpoints).not.toHaveBeenCalled()
    expect(guideLines.length).toBe(1)
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
    // Direction is the pose-mapped in-instance edge direction (+Y), not the
    // plain edge_endpoints stub's (+X) — proves the right path resolved it.
    const [, , , dx, dy, dz] = guideLines[0]
    expect([dx, dy, dz]).toEqual([0, 1, 0])
  })

  it('a definition-owned sketch-edge snap with no instance of its own resolves through the instance edit context', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)
    tool.setEditContext({ kind: 'instance', id: 42n, component: 5n })

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'sketch-edge', sketch: 8n, element: 6n }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 1.5, y: 0, z: 0 }), RAY) // pull sideways (edge runs +Z here)
    tool.onPointerDown(makeSnap({ x: 1.5, y: 0, z: 0 }), RAY) // commit

    const wasm = scene as unknown as {
      sketch_edge_endpoints_in_instance: ReturnType<typeof vi.fn>
      sketch_edge_endpoints: ReturnType<typeof vi.fn>
    }
    expect(wasm.sketch_edge_endpoints_in_instance).toHaveBeenCalledWith(42n, 8n, 6n)
    expect(wasm.sketch_edge_endpoints).not.toHaveBeenCalled()
    expect(guideLines.length).toBe(1)
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
    // Direction is the in-instance stub's (+Z), confirming the edit-context
    // instance id (not just a snap-carried one) drove the resolution.
    const [, , , dx, dy, dz] = guideLines[0]
    expect([dx, dy, dz]).toEqual([0, 0, 1])
  })

  it('a plain WORLD sketch hovered inside an instance edit context falls back to sketch_edge_endpoints', () => {
    const { scene, guideLines } = makeWasmScene()
    ;(scene as unknown as { sketch_edge_endpoints_in_instance: ReturnType<typeof vi.fn> })
      .sketch_edge_endpoints_in_instance.mockReturnValue(undefined) // kernel refuses: owner mismatch
    const { tool, onGuideCreated } = makeTool(scene)
    tool.setEditContext({ kind: 'instance', id: 42n, component: 5n })

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'sketch-edge', sketch: 8n, element: 6n }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY) // pull sideways (edge runs +X here)
    tool.onPointerDown(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY) // commit

    const wasm = scene as unknown as {
      sketch_edge_endpoints_in_instance: ReturnType<typeof vi.fn>
      sketch_edge_endpoints: ReturnType<typeof vi.fn>
    }
    expect(wasm.sketch_edge_endpoints_in_instance).toHaveBeenCalledWith(42n, 8n, 6n)
    expect(wasm.sketch_edge_endpoints).toHaveBeenCalledWith(8n, 6n)
    expect(guideLines.length).toBe(1)
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
    // Direction is the plain sketch_edge_endpoints stub's (+X) — the fallback ran.
    const [, , , dx, dy, dz] = guideLines[0]
    expect([dx, dy, dz]).toEqual([1, 0, 0])
  })

  it('a GROUP-member edge (a world-space object nested under a group) still resolves via the plain edge_endpoints path', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)

    // A grouped object is still is_world() in the kernel — no `instance` on
    // the snap, exactly like an ungrouped object edge. This regression test
    // just confirms that groups were never routed through the new
    // in-instance path and stay that way.
    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 12n, element: 4n }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY)

    const wasm = scene as unknown as {
      edge_endpoints: ReturnType<typeof vi.fn>
      edge_endpoints_in_instance: ReturnType<typeof vi.fn>
    }
    expect(wasm.edge_endpoints).toHaveBeenCalledWith(12n, 4n)
    expect(wasm.edge_endpoints_in_instance).not.toHaveBeenCalled()
    expect(guideLines.length).toBe(1)
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
    const [, , , dx, dy, dz] = guideLines[0]
    expect([dx, dy, dz]).toEqual([1, 0, 0])
  })
})

describe('TapeMeasureTool — parallel guides from axes and guide lines (playtest: guide off an axis)', () => {
  it('an on-axis snap enters parallel mode and commits a guide parallel to the axis', () => {
    const { scene, guideLines, guidePoints } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)

    // The kernel resolves the axis ANALYTICALLY: the snap carries the
    // on-line point and the axis direction, no element handle at all.
    tool.onPointerDown(
      makeSnap({ x: 2, y: 0, z: 0, kind: 'on-axis', direction: [1, 0, 0] }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 2, y: 1, z: 0 }), RAY) // pull off the axis
    tool.onPointerDown(makeSnap({ x: 2, y: 1, z: 0 }), RAY) // commit

    expect(guideLines.length).toBe(1)
    expect(guidePoints.length).toBe(0)
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
    const [ox, oy, oz, dx, dy, dz] = guideLines[0]
    expect([dx, dy, dz]).toEqual([1, 0, 0]) // parallel to the red axis
    expect([ox, oy, oz]).toEqual([2, 1, 0]) // through the pulled-to point
  })

  it('a typed exact offset commits the axis-parallel guide at that distance', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(
      makeSnap({ x: 0.05, y: 0, z: 0, kind: 'on-axis', direction: [1, 0, 0] }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 0.05, y: 0.005, z: 0 }), RAY) // cm-scale pull
    const key = (k: string) => ({ key: k, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent
    for (const k of ['0', '.', '0', '2']) tool.onKey(key(k))
    tool.onKey(key('Enter'))

    expect(guideLines.length).toBe(1)
    const [ox, oy, oz, dx, dy, dz] = guideLines[0]
    expect([dx, dy, dz]).toEqual([1, 0, 0])
    expect(ox).toBeCloseTo(0.05, 12)
    expect(oy).toBeCloseTo(0.02, 12) // exactly 2 cm off the axis
    expect(oz).toBeCloseTo(0, 12)
  })

  it('an on-guide snap sources a parallel guide from the existing guide line', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(
      makeSnap({ x: 1, y: 2, z: 0, kind: 'on-guide', direction: [0, 1, 0] }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 1.5, y: 2, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 1.5, y: 2, z: 0 }), RAY)

    expect(guideLines.length).toBe(1)
    const [ox, , , dx, dy, dz] = guideLines[0]
    expect([dx, dy, dz]).toEqual([0, 1, 0])
    expect(ox).toBeCloseTo(1.5, 12)
  })

  it('an on-axis snap WITHOUT a direction falls back to measure mode (no throw)', () => {
    const { scene, guideLines, guidePoints } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 2, y: 0, z: 0, kind: 'on-axis' }), RAY)
    tool.onPointerDown(makeSnap({ x: 3, y: 1, z: 0, kind: 'ground' }), RAY)

    // WP-7 item 3: measure ended in empty space → point AND line, no throw.
    expect(guideLines.length).toBe(1)
    expect(guidePoints.length).toBe(1)
  })

  it('the measure flow still drops a guide point in empty space', () => {
    const { scene, guidePoints } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 1, y: 1, z: 0, kind: 'ground' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 1, z: 0, kind: 'ground' }), RAY)
    tool.onPointerDown(makeSnap({ x: 2, y: 1, z: 0, kind: 'ground' }), RAY)

    expect(guidePoints).toEqual([[2, 1, 0]])
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
  })
})

describe('TapeMeasureTool — a first click on the line where two objects\' faces meet', () => {
  const meeting: [[number, number, number], [number, number, number]] = [[0, 1, 5], [0, 1, 9]]
  const onLine = (over: Partial<Snap> = {}): Snap => makeSnap({
    x: 0, y: 1, z: 6, kind: 'on-intersection-line', elementKind: 'meeting-line',
    object: 7n, element: 1n, meetingLine: meeting, ...over,
  })

  it('starts a parallel guide along the line, offset by the cursor, without any edge lookup', () => {
    const { scene, guideLines, guidePoints } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)
    tool.onPointerDown(onLine(), RAY)
    tool.onPointerMove(makeSnap({ x: 3, y: 1, z: 6 }), RAY) // pull sideways
    tool.onPointerDown(makeSnap({ x: 3, y: 1, z: 6 }), RAY)

    expect(guideLines.length).toBe(1)
    expect(guidePoints.length).toBe(0)
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
    const [ox, oy, oz, dx, dy, dz] = guideLines[0]
    expect([dx, dy, dz]).toEqual([0, 0, 1]) // along the line, a to b
    expect(ox).toBeCloseTo(3, 12)
    expect(oy).toBeCloseTo(1, 12)
    expect(oz).toBeCloseTo(6, 12)
    const wasm = scene as unknown as Record<string, ReturnType<typeof vi.fn>>
    expect(wasm.edge_endpoints).not.toHaveBeenCalled()
    expect(wasm.sketch_edge_endpoints).not.toHaveBeenCalled()
    expect(wasm.edge_endpoints_in_instance).not.toHaveBeenCalled()
  })

  it('a typed offset commits the guide exactly that far from the line', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool } = makeTool(scene)
    tool.onPointerDown(onLine(), RAY)
    tool.onPointerMove(makeSnap({ x: 0.5, y: 1, z: 6 }), RAY)
    typeAndEnter(tool, '0.25')
    expect(guideLines.length).toBe(1)
    const [ox, oy, oz, dx, dy, dz] = guideLines[0]
    expect([dx, dy, dz]).toEqual([0, 0, 1])
    expect(ox).toBeCloseTo(0.25, 12)
    expect(oy).toBeCloseTo(1, 12)
    expect(oz).toBeCloseTo(6, 12)
  })

  it('Esc cancels the gesture with no guide', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)
    tool.onPointerDown(onLine(), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 1, z: 6 }), RAY)
    pressKey(tool, 'Escape')
    tool.onPointerDown(makeSnap({ x: 4, y: 1, z: 6 }), RAY) // a fresh gesture starts, not a commit
    expect(guideLines.length).toBe(0)
    expect(onGuideCreated).not.toHaveBeenCalled()
  })

  it('a degenerate line falls back to measuring', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool } = makeTool(scene)
    tool.onPointerDown(onLine({ meetingLine: [[0, 1, 5], [0, 1, 5]] }), RAY)
    tool.onPointerDown(makeSnap({ x: 3, y: 3, z: 0, kind: 'ground' }), RAY)
    // measure mode in empty space drops the point and the line through p0..p1
    const [, , , dx] = guideLines[0]
    expect(dx).not.toBe(0)
  })

  it('its midpoint and its ends stay point snaps that measure', () => {
    for (const kind of ['midpoint', 'intersection']) {
      const { scene, guideLines } = makeWasmScene()
      const { tool, onGuideCreated } = makeTool(scene)
      tool.onPointerDown(onLine({ kind, z: 7 }), RAY)
      tool.onPointerMove(makeSnap({ x: 3, y: 1, z: 7 }), RAY)
      tool.onPointerDown(makeSnap({ x: 3, y: 1, z: 7, kind: 'endpoint', object: 8n }), RAY)
      // Measured between two points on geometry: no guide.
      expect(guideLines.length, kind).toBe(0)
      expect(onGuideCreated, kind).not.toHaveBeenCalled()
    }
  })

  it('Shop Mode (measure only) still measures from the clicked point', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool } = makeTool(scene, { measureOnly: true })
    tool.onPointerDown(onLine(), RAY)
    tool.onPointerMove(makeSnap({ x: 3, y: 1, z: 6, kind: 'endpoint', object: 8n }), RAY)
    tool.onPointerDown(makeSnap({ x: 3, y: 1, z: 6, kind: 'endpoint', object: 8n }), RAY)
    expect(guideLines.length).toBe(0)
  })
})

// From-point axis inference (WP-5, Kurt's requirement #5 — the headline
// feature of this work package): `anchor: p0` turns on the kernel's soft
// 5°-cone `SnapKind::OnAxis` inference for a from-point measurement.
describe('TapeMeasureTool — from-point axis inference', () => {
  it('measure-stage snapConstraint() always includes anchor: p0 once a gesture has started', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 1, y: 2, z: 3, kind: 'ground' }), RAY)
    expect(tool.snapConstraint(RAY)).toEqual({ anchor: [1, 2, 3] })
  })

  it('idle snapConstraint() carries no anchor — nothing to anchor to yet', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    // No sketch under the cursor in this fixture (see makeWasmScene) —
    // idle, unconstrained: null, not an anchor-carrying constraint.
    expect(tool.snapConstraint(RAY)).toBeNull()
  })

  it('the anchor clears once the gesture ends — the NEXT gesture reports its own p0', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 1, y: 1, z: 0, kind: 'ground' }), RAY)
    tool.onPointerDown(makeSnap({ x: 2, y: 2, z: 0, kind: 'ground' }), RAY) // commit, back to idle

    expect(tool.snapConstraint(RAY)).toBeNull() // idle again, no sketch hovered

    tool.onPointerDown(makeSnap({ x: 5, y: 6, z: 0, kind: 'ground' }), RAY)
    expect(tool.snapConstraint(RAY)).toEqual({ anchor: [5, 6, 0] })
  })
})

// Resize-the-model confirmation (design tool-parity §3): typing a length
// right after measuring between two REAL, already-known points arms a
// confirmation instead of dropping a guide point immediately.
describe('TapeMeasureTool — resize-the-model confirmation', () => {
  it('arms with the kernel\'s reason when it blocks the size', () => {
    const { scene } = makeWasmScene()
    const verdict = vi.fn((factor: number) => (factor < 1e-3 ? 'RescaleLeavesComponentUnopenable' : undefined))
    Object.assign(scene, { rescale_blocked: verdict })
    for (const [typed, blocked] of [['0.0001', 'RescaleLeavesComponentUnopenable'], ['3', undefined]] as const) {
      const { tool, onRescaleArmed } = makeTool(scene)
      tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
      tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
      typeAndEnter(tool, typed)
      expect(onRescaleArmed).toHaveBeenCalledTimes(1)
      expect(onRescaleArmed.mock.calls[0][0].blocked).toBe(blocked)
    }
    expect(scene.rescale_document).not.toHaveBeenCalled()
  })

  it('arms the confirmation when both measured points rest on real geometry', () => {
    const { scene, guidePoints } = makeWasmScene()
    const { tool, onRescaleArmed } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '3')

    expect(onRescaleArmed).toHaveBeenCalledTimes(1)
    const info = onRescaleArmed.mock.calls[0][0]
    expect(info.currentDistance).toBeCloseTo(2)
    expect(info.typedDistance).toBeCloseTo(3)
    expect(info.factor).toBeCloseTo(1.5)
    // The measurement's FIRST point (group-session.md's scoped-rescale
    // anchor) — the second click's endpoint plays no part in it.
    expect(info.anchor).toEqual([0, 0, 0])
    // Nothing committed yet — the decision is still pending.
    expect(guidePoints.length).toBe(0)
    expect(scene.rescale_document).not.toHaveBeenCalled()
    expect(tool.capturingInput()).toBe(true)
  })

  it('confirmRescale applies rescale_document with the armed factor and returns to idle', () => {
    const { scene } = makeWasmScene()
    const { tool, onRescaleApplied } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '3')

    tool.confirmRescale()

    expect(scene.rescale_document).toHaveBeenCalledWith(1.5)
    // The factor is passed through to the callback so the Viewport can
    // re-scale the camera about the same world-origin pivot (tool-parity §3
    // "the view jumps around" fix) — see viewport/math.test.ts for the pure
    // scaling math itself. `scoped` is false — no `confirmRescale` argument
    // was passed, the pre-existing whole-model default.
    expect(onRescaleApplied).toHaveBeenCalledWith(1.5, false)
    expect(tool.capturingInput()).toBe(false)
  })

  // Scoped rescale (docs/design/group-session.md's "Tape Measure scoped
  // rescale"): `confirmRescale(true, …)` — the caller's decision, made from
  // its own `sessionStack` at arm time and threaded straight through here —
  // calls `rescale_session` anchored at the measurement's first point
  // instead of `rescale_document`, and reports `scoped: true` to the
  // Viewport so it skips the camera/grid companion scaling.
  it('confirmRescale(true, …) applies rescale_session anchored at the measured first point', () => {
    const { scene } = makeWasmScene()
    const { tool, onRescaleApplied } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 1, y: 2, z: 3, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 3, y: 2, z: 3, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '3')

    tool.confirmRescale(true, 'Group 1')

    expect(scene.rescale_document).not.toHaveBeenCalled()
    expect(scene.rescale_session).toHaveBeenCalledWith(1.5, 1, 2, 3)
    expect(onRescaleApplied).toHaveBeenCalledWith(1.5, true)
    expect(tool.capturingInput()).toBe(false)
  })

  it('a refused rescale_session toasts a scoped-aware message and still returns to idle', () => {
    const { scene } = makeWasmScene()
    ;(scene as unknown as { rescale_session: ReturnType<typeof vi.fn> }).rescale_session.mockImplementation(() => {
      throw new Error('ExplodeSessionNotOpen: no session frame is open')
    })
    const { tool, onToast } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '3')

    tool.confirmRescale(true, 'Group 1')

    expect(onToast).toHaveBeenCalledWith(expect.stringContaining("Couldn't resize Group 1:"))
    expect(tool.capturingInput()).toBe(false)
  })

  it('cancelRescale falls through to the normal guide-point commit', () => {
    const { scene, guidePoints } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '3')

    tool.cancelRescale()

    expect(scene.rescale_document).not.toHaveBeenCalled()
    expect(guidePoints.length).toBe(1)
    // The 3 m typed distance along +X from the origin.
    expect(guidePoints[0][0]).toBeCloseTo(3)
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
    expect(tool.capturingInput()).toBe(false)
  })

  it('cancelRescale uses the createGuides snapshot from ARM time, not the live value (Fix 3 regression)', () => {
    // Armed while `createGuides` was true (the default — Ctrl/Cmd not held
    // at typing time); Ctrl/Cmd then gets held WHILE the confirmation dialog
    // is open (dispatched live from window-level listeners, per
    // setGuideCreationSuppressed's own doc) before Cancel is clicked. The
    // fallback guide drop must still behave as armed — guides ARE created —
    // not as the live (now-false) value would suggest.
    const { scene, guidePoints } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '3') // arms with createGuides === true

    tool.setGuideCreationSuppressed(true) // Ctrl held while the dialog is open — live createGuides -> false
    tool.cancelRescale()

    expect(guidePoints.length).toBe(1) // still created, per the ARMED (true) snapshot
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
    // The snapshot only governs this one call — createGuides is back to its
    // normal default afterward, via _resetToIdle().
    expect((tool as unknown as { createGuides: boolean }).createGuides).toBe(true)
  })

  it('the symmetric case: armed while createGuides was false, live value toggled back to true before Cancel — still no guide', () => {
    const { scene, guidePoints } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.setGuideCreationSuppressed(true) // Ctrl held before/at arm time
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '3') // arms with createGuides === false

    tool.setGuideCreationSuppressed(false) // Ctrl released while the dialog is open — live createGuides -> true
    tool.cancelRescale()

    expect(guidePoints.length).toBe(0) // still suppressed, per the ARMED (false) snapshot
    expect(onGuideCreated).not.toHaveBeenCalled()
    expect((tool as unknown as { createGuides: boolean }).createGuides).toBe(true) // reset by _resetToIdle()
  })

  it('Escape while pending behaves like Cancel (drops the guide, no rescale)', () => {
    const { scene, guidePoints } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '3')

    tool.onKey({ key: 'Escape' } as KeyboardEvent)

    expect(scene.rescale_document).not.toHaveBeenCalled()
    expect(guidePoints.length).toBe(1)
    expect(tool.capturingInput()).toBe(false)
  })

  it('does not arm when either endpoint is in empty space — commits the guide normally', () => {
    const { scene, guidePoints } = makeWasmScene()
    const { tool, onRescaleArmed } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'ground' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'ground' }), RAY)
    typeAndEnter(tool, '3')

    expect(onRescaleArmed).not.toHaveBeenCalled()
    expect(guidePoints.length).toBe(1)
  })

  it('does not arm for a non-positive typed length', () => {
    const { scene, guidePoints } = makeWasmScene()
    const { tool, onRescaleArmed } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '-3')

    expect(onRescaleArmed).not.toHaveBeenCalled()
    expect(guidePoints.length).toBe(1) // the normal (recessed-direction) commit still ran
  })

  it('confirmRescale/cancelRescale are safe no-ops when nothing is pending', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    expect(() => tool.confirmRescale()).not.toThrow()
    expect(() => tool.cancelRescale()).not.toThrow()
    expect(scene.rescale_document).not.toHaveBeenCalled()
  })

  it('a refused rescale_document toasts and still returns to idle', () => {
    const { scene } = makeWasmScene()
    ;(scene as unknown as { rescale_document: ReturnType<typeof vi.fn> }).rescale_document.mockImplementation(() => {
      throw new Error('InvalidRescaleFactor: rescale factor must be a positive, finite number')
    })
    const { tool, onToast } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '3')
    tool.confirmRescale()

    expect(onToast).toHaveBeenCalledTimes(1)
    expect(tool.capturingInput()).toBe(false)
  })
})

// Scoped-rescale arm gate (adversarial-review finding 6, group-session.md):
// inference/snapping stays unscoped while a session is open, so a
// measurement's two points can land on geometry OUTSIDE the open session —
// arming a scoped resize on one would translate the session's contents by a
// wrong anchor while the measured distance itself never changes. `setSessionScope`
// (the Viewport's push, mirrored here directly) gates the arm on BOTH
// endpoints' own `object`/`instance`/`sketch` attribution.
describe('TapeMeasureTool — scoped-rescale arm gate (adversarial-review finding 6)', () => {
  it('arms normally when both endpoints are on in-scope OBJECT geometry', () => {
    const { scene } = makeWasmScene()
    const { tool, onRescaleArmed, onToast } = makeTool(scene)
    tool.setSessionScope({ objectIds: new Set([7n]), instanceIds: new Set(), sketchIds: new Set() })

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint', object: 7n }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint', object: 7n }), RAY)
    typeAndEnter(tool, '3')

    expect(onRescaleArmed).toHaveBeenCalledTimes(1)
    expect(onToast).not.toHaveBeenCalled()
  })

  it('declines the arm — toast, no dialog, falls through to the ordinary guide commit — when the SECOND endpoint is on OUT-of-scope geometry', () => {
    const { scene, guidePoints } = makeWasmScene()
    const { tool, onRescaleArmed, onToast } = makeTool(scene)
    tool.setSessionScope({ objectIds: new Set([7n]), instanceIds: new Set(), sketchIds: new Set() })

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint', object: 7n }), RAY) // in scope
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint', object: 42n }), RAY) // NOT in scope
    typeAndEnter(tool, '3')

    expect(onRescaleArmed).not.toHaveBeenCalled()
    expect(onToast).toHaveBeenCalledTimes(1)
    expect(onToast.mock.calls[0][0]).toMatch(/outside the open group or component/i)
    // Declined arms fall through exactly like an empty-space endpoint would:
    // the ordinary typed-exact guide-point commit still runs.
    expect(guidePoints.length).toBe(1)
    expect(scene.rescale_document).not.toHaveBeenCalled()
    expect(scene.rescale_session).not.toHaveBeenCalled()
  })

  it('declines the arm when the FIRST endpoint is on out-of-scope geometry, even though the second is in scope', () => {
    const { scene } = makeWasmScene()
    const { tool, onRescaleArmed, onToast } = makeTool(scene)
    tool.setSessionScope({ objectIds: new Set([7n]), instanceIds: new Set(), sketchIds: new Set() })

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint', object: 42n }), RAY) // NOT in scope
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint', object: 7n }), RAY) // in scope
    typeAndEnter(tool, '3')

    expect(onRescaleArmed).not.toHaveBeenCalled()
    expect(onToast).toHaveBeenCalledTimes(1)
  })

  // An edge crossing carries only the first crossed edge's provenance; the
  // other edge through the same point may be outside the session, so a
  // crossing never anchors a scoped rescale, at either end.
  const crossing = (x: number) =>
    makeSnap({ x, y: 0, z: 0, kind: 'intersection', elementKind: 'edge', object: 7n, element: 1n })
  const inScope = () => ({ objectIds: new Set([7n]), instanceIds: new Set<bigint>(), sketchIds: new Set<bigint>() })

  it('declines when the FIRST endpoint is an edge crossing, though its reported edge is in scope', () => {
    const { scene } = makeWasmScene()
    const { tool, onRescaleArmed, onToast } = makeTool(scene)
    tool.setSessionScope(inScope())

    tool.onPointerDown(crossing(0), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint', object: 7n }), RAY)
    typeAndEnter(tool, '3')

    expect(onRescaleArmed).not.toHaveBeenCalled()
    expect(onToast).toHaveBeenCalledTimes(1)
    expect(onToast.mock.calls[0][0]).toMatch(/outside the open group or component/i)
  })

  it('declines when the SECOND endpoint is an edge crossing, live and from the recall', () => {
    const { scene } = makeWasmScene()
    const { tool, onRescaleArmed, onToast } = makeTool(scene)
    tool.setSessionScope(inScope())

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint', object: 7n }), RAY)
    tool.onPointerMove(crossing(2), RAY)
    typeAndEnter(tool, '3')
    expect(onRescaleArmed).not.toHaveBeenCalled()
    expect(onToast).toHaveBeenCalledTimes(1)

    // Measured with two clicks, then typed: the recalled arm declines too.
    tool.onPointerDown(makeSnap({ x: 0, y: 1, z: 0, kind: 'endpoint', object: 7n }), RAY)
    tool.onPointerMove(crossing(2), RAY)
    tool.onPointerDown(crossing(2), RAY)
    typeAndEnter(tool, '3')
    expect(onRescaleArmed).not.toHaveBeenCalled()
    expect(onToast).toHaveBeenCalledTimes(2)
    expect(onToast.mock.calls[1][0]).toMatch(/outside the open group or component/i)
  })

  // The line where two owners' faces meet carries only the first face's
  // provenance the same way, so it never anchors a scoped rescale either.
  it('declines when an endpoint is on the middle of the line where two objects\' faces meet', () => {
    const meeting: [[number, number, number], [number, number, number]] = [
      [0, -1, 0],
      [0, 1, 0],
    ]
    for (const kind of ['midpoint']) {
      const { scene } = makeWasmScene()
      const { tool, onRescaleArmed, onToast } = makeTool(scene)
      tool.setSessionScope(inScope())
      tool.onPointerDown(
        makeSnap({ x: 0, y: 0, z: 0, kind, elementKind: 'meeting-line', object: 7n, element: 1n, meetingLine: meeting }),
        RAY,
      )
      tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint', object: 7n }), RAY)
      typeAndEnter(tool, '3')
      expect(onRescaleArmed).not.toHaveBeenCalled()
      expect(onToast).toHaveBeenCalledTimes(1)
      expect(onToast.mock.calls[0][0]).toMatch(/outside the open group or component/i)
    }
  })

  it('with no session open, a crossing arms the whole-model resize as before', () => {
    const { scene } = makeWasmScene()
    const { tool, onRescaleArmed, onToast } = makeTool(scene)

    tool.onPointerDown(crossing(0), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint', object: 7n }), RAY)
    typeAndEnter(tool, '3')

    expect(onRescaleArmed).toHaveBeenCalledTimes(1)
    expect(onToast).not.toHaveBeenCalled()
  })

  it('an INSTANCE-attributed endpoint (object reached through a placed component) is gated on the instance id, not the definition-local object id', () => {
    const { scene } = makeWasmScene()
    const { tool, onRescaleArmed } = makeTool(scene)
    tool.setSessionScope({ objectIds: new Set(), instanceIds: new Set([50n]), sketchIds: new Set() })

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint', object: 3n, instance: 50n }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint', object: 3n, instance: 50n }), RAY)
    typeAndEnter(tool, '3')

    expect(onRescaleArmed).toHaveBeenCalledTimes(1)
  })

  it('the same instance-attributed endpoint declines when the PLACEMENT (not the definition object) is out of scope', () => {
    const { scene } = makeWasmScene()
    const { tool, onRescaleArmed, onToast } = makeTool(scene)
    // The definition-local object id (3n) happens to coincide with something
    // in `objectIds` — the gate must still key off `instance`, not `object`,
    // once a snap carries both.
    tool.setSessionScope({ objectIds: new Set([3n]), instanceIds: new Set([50n]), sketchIds: new Set() })

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint', object: 3n, instance: 50n }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint', object: 3n, instance: 99n }), RAY) // different placement
    typeAndEnter(tool, '3')

    expect(onRescaleArmed).not.toHaveBeenCalled()
    expect(onToast).toHaveBeenCalledTimes(1)
  })

  it('a SKETCH-attributed endpoint is gated on sketchIds', () => {
    const { scene } = makeWasmScene()
    const { tool, onRescaleArmed, onToast } = makeTool(scene)
    tool.setSessionScope({ objectIds: new Set(), instanceIds: new Set(), sketchIds: new Set([8n]) })

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint', elementKind: 'sketch-edge', sketch: 8n }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint', elementKind: 'sketch-edge', sketch: 9n }), RAY) // different sketch
    typeAndEnter(tool, '3')

    expect(onRescaleArmed).not.toHaveBeenCalled()
    expect(onToast).toHaveBeenCalledTimes(1)
  })

  it('imposes no restriction at all when no session is open (setSessionScope(null), the default)', () => {
    const { scene } = makeWasmScene()
    const { tool, onRescaleArmed } = makeTool(scene)
    // Never called `setSessionScope` — `_sessionScope` starts `null`.

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint', object: 7n }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint', object: 42n }), RAY)
    typeAndEnter(tool, '3')

    expect(onRescaleArmed).toHaveBeenCalledTimes(1)
  })

  it('an out-of-scope RECALLED arm (idle "5" + Enter) declines too, restoring the frozen reading and leaving the recall intact', () => {
    const { scene } = makeWasmScene()
    const { tool, onRescaleArmed, onToast, onMeasurement } = makeTool(scene)
    tool.setSessionScope({ objectIds: new Set([7n]), instanceIds: new Set(), sketchIds: new Set() })

    // A real two-click measurement, both ends on IN-scope geometry, so the
    // recall is recorded.
    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint', object: 7n }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint', object: 7n }), RAY)
    tool.onPointerDown(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint', object: 7n }), RAY)

    // The scope then narrows (e.g. a DIFFERENT, smaller session opened) so
    // the SAME recalled measurement no longer qualifies.
    tool.setSessionScope({ objectIds: new Set([99n]), instanceIds: new Set(), sketchIds: new Set() })

    pressKey(tool, '5')
    pressKey(tool, 'Enter')

    expect(onRescaleArmed).not.toHaveBeenCalled()
    expect(onToast).toHaveBeenCalledTimes(1)
    const last = onMeasurement.mock.calls[onMeasurement.mock.calls.length - 1]
    expect(last).toEqual([formatLength(2), { frozen: true }]) // frozen original reading restored

    // The recall itself survives — a fresh in-scope measurement (or a
    // widened scope) could still use it; this mirrors `cancelRescale`'s own
    // fromRecall contract.
    expect(tool.capturesKey('5')).toBe(true)
  })
})

// Preview rendering — the guide-preview line + offset connector's colors
// (tape-measure-rework WP-6): the long guide line always reads neutral
// (GUIDE_COLOR), while the connector (parallel mode) and the measure segment
// (measure mode) pick up the axis-color rule shared with LineTool/
// ProtractorTool/SliceTool's own axis previews.
describe('TapeMeasureTool — preview connector/segment color (WP-6)', () => {
  it('the long guide-preview line is always the neutral GUIDE_COLOR, regardless of offset direction', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 1, y: 1, z: 0 }), RAY) // pull straight +Y — an axis-aligned offset

    const { previewLine } = previewInternals(tool)
    expect(previewLine).not.toBeNull()
    const mat = previewLine!.material as THREE.LineBasicMaterial
    expect(mat.color.getHex()).toBe(new THREE.LineBasicMaterial({ color: GUIDE_COLOR }).color.getHex())
  })

  it('an axis-aligned offset (parallel mode) colors the connector by the matching drawing axis', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    // Edge is +X (0,0,0)-(2,0,0) per the edge_endpoints stub; edgePoint is
    // the (1,0,0) pick. Pulling the cursor straight to (1,1,0) offsets
    // exactly along +Y — within 3 degrees of the green drawing axis.
    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 1, y: 1, z: 0 }), RAY)

    const { previewConnector } = previewInternals(tool)
    expect(previewConnector).not.toBeNull()
    const mat = previewConnector!.material as THREE.LineBasicMaterial
    expect(mat.color.getHex()).toBe(expectedPreviewColorHex([0, 1, 0]))
  })

  it('a 45-degree-off-axis offset colors the connector with the neutral GUIDE_COLOR fallback', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    // Offset direction (0, 1, 1)/sqrt(2) sits exactly 45 degrees off both the
    // green (Y) and blue (Z) axes — comfortably outside the 3-degree tolerance.
    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 1, y: 1, z: 1 }), RAY)

    const { previewConnector } = previewInternals(tool)
    expect(previewConnector).not.toBeNull()
    const mat = previewConnector!.material as THREE.LineBasicMaterial
    expect(mat.color.getHex()).toBe(new THREE.LineBasicMaterial({ color: GUIDE_COLOR }).color.getHex())
    // Sanity: this really is the neutral fallback, not a coincidentally
    // matching axis color.
    expect(mat.color.getHex()).not.toBe(expectedPreviewColorHex([0, 1, 0]))
    expect(mat.color.getHex()).not.toBe(expectedPreviewColorHex([0, 0, 1]))
  })

  it("the connector's endpoints are exactly edgePoint and origin", () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 1, y: 0.4, z: 0.3 }), RAY)

    const { previewConnector } = previewInternals(tool)
    expect(previewConnector).not.toBeNull()
    const pos = Array.from(previewConnector!.geometry.attributes.position.array)
    // edgePoint (1,0,0) -> origin (1, 0.4, 0.3) — the offset is already
    // exactly perpendicular to the +X edge, so origin equals the pulled-to
    // cursor position unchanged. Float32 storage, so compare with tolerance.
    const expected = [1, 0, 0, 1, 0.4, 0.3]
    for (let i = 0; i < expected.length; i++) {
      expect(pos[i]).toBeCloseTo(expected[i], 6)
    }
  })

  it('no connector is built when edgePoint and origin coincide (cursor still on the edge)', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    // Collinear with the edge — zero perpendicular offset.
    tool.onPointerMove(makeSnap({ x: 1.5, y: 0, z: 0 }), RAY)

    const { previewLine, previewConnector } = previewInternals(tool)
    expect(previewConnector).toBeNull()
    expect(previewLine).not.toBeNull() // the long guide line still draws
  })

  it('the measure-stage p0->p1 segment picks up the same axis-color rule', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'ground' }), RAY)
    tool.onPointerMove(makeSnap({ x: 0, y: 3, z: 0, kind: 'ground' }), RAY) // +Y, axis-aligned

    const { previewLine } = previewInternals(tool)
    expect(previewLine).not.toBeNull()
    const mat = previewLine!.material as THREE.LineBasicMaterial
    expect(mat.color.getHex()).toBe(expectedPreviewColorHex([0, 1, 0]))
  })

  it('disposing (cancel) tears down every geometry and material the preview created — no leaked THREE resources', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 1, y: 1, z: 0 }), RAY) // both guide line + connector present

    const { previewLine, previewConnector } = previewInternals(tool)
    expect(previewLine).not.toBeNull()
    expect(previewConnector).not.toBeNull()

    const preview = (tool as unknown as { preview: THREE.Group }).preview
    expect(preview.children.length).toBe(2)

    const lineGeoSpy = vi.spyOn(previewLine!.geometry, 'dispose')
    const lineMatSpy = vi.spyOn(previewLine!.material as THREE.Material, 'dispose')
    const connGeoSpy = vi.spyOn(previewConnector!.geometry, 'dispose')
    const connMatSpy = vi.spyOn(previewConnector!.material as THREE.Material, 'dispose')

    tool.cancel()

    expect(lineGeoSpy).toHaveBeenCalledTimes(1)
    expect(lineMatSpy).toHaveBeenCalledTimes(1)
    expect(connGeoSpy).toHaveBeenCalledTimes(1)
    expect(connMatSpy).toHaveBeenCalledTimes(1)
    expect(preview.children.length).toBe(0)

    const after = previewInternals(tool)
    expect(after.previewLine).toBeNull()
    expect(after.previewConnector).toBeNull()
  })
})

// Ctrl/Cmd measure-only mode (tape-measure-rework WP-7 item 1): holding
// Ctrl (Windows/Linux) or Cmd (macOS) during a gesture takes the measurement
// WITHOUT creating a guide, same as SketchUp.
describe('TapeMeasureTool — Ctrl/Cmd measure-only mode (WP-7 item 1)', () => {
  it('a suppressed measure-mode gesture completes the readout but creates neither a guide line nor a guide point', () => {
    const { scene, guideLines, guidePoints } = makeWasmScene()
    const { tool, onMeasurement, onGuideCreated } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'ground' }), RAY)
    tool.setGuideCreationSuppressed(true) // Ctrl/Cmd held mid-gesture
    tool.onPointerMove(makeSnap({ x: 3, y: 0, z: 0, kind: 'ground' }), RAY)
    tool.onPointerDown(makeSnap({ x: 3, y: 0, z: 0, kind: 'ground' }), RAY) // commit

    expect(guideLines.length).toBe(0)
    expect(guidePoints.length).toBe(0)
    expect(onGuideCreated).not.toHaveBeenCalled()
    // The readout still happened at some point in the gesture (the final
    // call, from `_resetToIdle`'s default 'freeze' mode, re-pushes the last
    // reading with `frozen: true` rather than clearing it — check the history).
    const calls = onMeasurement.mock.calls.map((c) => c[0] as string)
    expect(calls.some((s) => /\d/.test(s))).toBe(true)
    expect(tool.capturingInput()).toBe(false) // the gesture still completed
  })

  it('suppresses a parallel-guide commit too, while the offset readout still updates', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool, onGuideCreated, onMeasurement } = makeTool(scene)

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    tool.setGuideCreationSuppressed(true)
    tool.onPointerMove(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY) // commit

    expect(guideLines.length).toBe(0)
    expect(onGuideCreated).not.toHaveBeenCalled()
    expect(tool.capturingInput()).toBe(false)
    const calls = onMeasurement.mock.calls.map((c) => c[0] as string)
    expect(calls.some((s) => /\d/.test(s))).toBe(true) // offset readout still ran
  })

  it('statusHint() reflects suppression while held, and stops reflecting it once released', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'ground' }), RAY)
    expect(tool.statusHint()).not.toContain('Measuring only')

    tool.setGuideCreationSuppressed(true)
    expect(tool.statusHint()).toContain('Measuring only')

    tool.setGuideCreationSuppressed(false)
    expect(tool.statusHint()).not.toContain('Measuring only')
  })

  it('releasing the modifier mid-gesture restores guide creation for the eventual commit', () => {
    const { scene, guideLines, guidePoints } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'ground' }), RAY)
    tool.setGuideCreationSuppressed(true)
    tool.onPointerMove(makeSnap({ x: 3, y: 0, z: 0, kind: 'ground' }), RAY)
    tool.setGuideCreationSuppressed(false) // released before the commit click
    tool.onPointerDown(makeSnap({ x: 3, y: 0, z: 0, kind: 'ground' }), RAY) // commit

    expect(guideLines.length).toBe(1)
    expect(guidePoints.length).toBe(1)
  })

  it('createGuides resets to true after cancel()/_resetToIdle()', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'ground' }), RAY)
    tool.setGuideCreationSuppressed(true)
    tool.cancel()

    expect((tool as unknown as { createGuides: boolean }).createGuides).toBe(true)
  })

  it('calling setGuideCreationSuppressed while idle does not throw and does not leak into the next gesture', () => {
    const { scene, guideLines, guidePoints } = makeWasmScene()
    const { tool } = makeTool(scene)

    expect(() => tool.setGuideCreationSuppressed(true)).not.toThrow()
    // Nothing is armed, so this held state does nothing observable — the
    // next click's own `setGuideCreationSuppressed` calls are what matter
    // in practice; here nothing else toggles it, so it simply carries
    // forward (consistent with "Ctrl already held before the first click").
    tool.setGuideCreationSuppressed(false)
    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'ground' }), RAY)
    tool.onPointerDown(makeSnap({ x: 2, y: 0, z: 0, kind: 'ground' }), RAY)

    expect(guideLines.length).toBe(1)
    expect(guidePoints.length).toBe(1)
  })
})

// Empty-space measure commit also drops a guide LINE, not just a guide
// point (tape-measure-rework WP-7 item 3) — mirrors SketchUp: measuring
// between two points in empty space leaves both the infinite guide line
// through them and a guide point at the second click.
describe('TapeMeasureTool — empty-space measure commit also drops a guide line (WP-7 item 3)', () => {
  it('a well-separated two-point commit calls add_guide_line with p0/the unit direction, and add_guide_point with p1', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'ground' }), RAY)
    tool.onPointerMove(makeSnap({ x: 0, y: 4, z: 3, kind: 'ground' }), RAY) // dist 5, dir (0, 0.8, 0.6)
    tool.onPointerDown(makeSnap({ x: 0, y: 4, z: 3, kind: 'ground' }), RAY) // commit

    const wasm = scene as unknown as {
      add_guide_line: ReturnType<typeof vi.fn>
      add_guide_point: ReturnType<typeof vi.fn>
    }
    expect(wasm.add_guide_line).toHaveBeenCalledTimes(1)
    const [ox, oy, oz, dx, dy, dz] = wasm.add_guide_line.mock.calls[0] as number[]
    expect([ox, oy, oz]).toEqual([0, 0, 0])
    expect(dx).toBeCloseTo(0, 12)
    expect(dy).toBeCloseTo(0.8, 12)
    expect(dz).toBeCloseTo(0.6, 12)

    expect(wasm.add_guide_point).toHaveBeenCalledTimes(1)
    expect(wasm.add_guide_point).toHaveBeenCalledWith(0, 4, 3)
  })

  it('a degenerate two-point commit (p1 === p0) skips the guide line but still drops the point', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 1, y: 1, z: 1, kind: 'ground' }), RAY)
    tool.onPointerDown(makeSnap({ x: 1, y: 1, z: 1, kind: 'ground' }), RAY) // commit, p1 === p0

    const wasm = scene as unknown as {
      add_guide_line: ReturnType<typeof vi.fn>
      add_guide_point: ReturnType<typeof vi.fn>
    }
    expect(wasm.add_guide_line).not.toHaveBeenCalled()
    expect(wasm.add_guide_point).toHaveBeenCalledTimes(1)
  })

  it('createGuides === false (WP-7 item 1) skips BOTH the line and the point together', () => {
    const { scene, guideLines, guidePoints } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'ground' }), RAY)
    tool.setGuideCreationSuppressed(true)
    tool.onPointerMove(makeSnap({ x: 3, y: 4, z: 0, kind: 'ground' }), RAY)
    tool.onPointerDown(makeSnap({ x: 3, y: 4, z: 0, kind: 'ground' }), RAY) // commit

    expect(guideLines.length).toBe(0)
    expect(guidePoints.length).toBe(0)
    expect(onGuideCreated).not.toHaveBeenCalled()
  })
})

// Persistent frozen readout (tape-measure-rework part 1): the corner widget
// keeps the last measurement on screen until the tool switches, instead of
// clearing on every commit/abort.
describe('TapeMeasureTool — persistent frozen readout', () => {
  it('a real two-click measure commit ends with the readout frozen at the final distance', () => {
    const { scene } = makeWasmScene()
    const { tool, onMeasurement } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerDown(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY) // commit

    const last = onMeasurement.mock.calls[onMeasurement.mock.calls.length - 1]
    expect(last).toEqual([formatLength(2), { frozen: true }])
  })

  it('cancel() after a frozen commit clears the readout', () => {
    const { scene } = makeWasmScene()
    const { tool, onMeasurement } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerDown(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY) // commit

    tool.cancel()

    const last = onMeasurement.mock.calls[onMeasurement.mock.calls.length - 1]
    expect(last).toEqual(['', { frozen: false }])
  })
})

// Units follow a frozen reading (settings.spec.ts line 14): the readout is
// formatted from its meters, so a units change re-shows the frozen value in
// the new units. A typed buffer is left as typed; a blank stays blank.
describe('TapeMeasureTool — frozen readout follows the units', () => {
  function commitTwoMetres(scene: WasmScene) {
    const made = makeTool(scene)
    made.tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    made.tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    made.tool.onPointerDown(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    return made
  }

  it('a frozen reading is re-shown in the new units after refreshLengthReadout()', () => {
    const prev = getLengthUnit()
    try {
      const { scene } = makeWasmScene()
      const { tool, onMeasurement } = commitTwoMetres(scene)
      const before = formatLength(2)

      setLengthUnit('mm')
      tool.refreshLengthReadout()

      const last = onMeasurement.mock.calls[onMeasurement.mock.calls.length - 1]
      expect(last).toEqual([formatLength(2), { frozen: true }])
      expect(last[0]).not.toBe(before)
    } finally {
      setLengthUnit(prev)
    }
  })

  it('a typed buffer open over the frozen reading is left as typed', () => {
    const prev = getLengthUnit()
    try {
      const { scene } = makeWasmScene()
      const { tool, onMeasurement } = commitTwoMetres(scene)
      pressKey(tool, '5')
      const typedCall = onMeasurement.mock.calls[onMeasurement.mock.calls.length - 1]

      setLengthUnit('mm')
      tool.refreshLengthReadout()

      expect(onMeasurement.mock.calls[onMeasurement.mock.calls.length - 1]).toEqual(typedCall)
    } finally {
      setLengthUnit(prev)
    }
  })

  it('after cancel() the readout is blank, and a units change does not bring it back', () => {
    const prev = getLengthUnit()
    try {
      const { scene } = makeWasmScene()
      const { tool, onMeasurement } = commitTwoMetres(scene)
      tool.cancel()

      setLengthUnit('mm')
      tool.refreshLengthReadout()

      const last = onMeasurement.mock.calls[onMeasurement.mock.calls.length - 1]
      expect(last).toEqual(['', { frozen: false }])
    } finally {
      setLengthUnit(prev)
    }
  })
})

// Retroactive rescale (tape-measure-rework part 2): typing a length AFTER a
// real two-click measurement (both ends on real geometry) re-arms the same
// "resize the model?" confirmation the mid-gesture typed path already had,
// with no need to have mouse and keyboard "in play" at the same time.
describe('TapeMeasureTool — retroactive rescale recall', () => {
  /** Click two real (on-geometry) points 2m apart, completing an ordinary
   *  eligible measurement, and return the tool + spies. */
  function measureEligible(scene: WasmScene) {
    const made = makeTool(scene)
    made.tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    made.tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    made.tool.onPointerDown(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    return made
  }

  it('a digit at idle after an ELIGIBLE commit opens the buffer with a live (non-frozen) echo', () => {
    const { scene } = makeWasmScene()
    const { tool, onMeasurement } = measureEligible(scene)

    expect(tool.capturesKey('5')).toBe(true)
    pressKey(tool, '5')

    const last = onMeasurement.mock.calls[onMeasurement.mock.calls.length - 1]
    expect(last[1]).toEqual({ frozen: false })
    expect(last[0]).toContain('5')
  })

  it('a digit at idle after an INELIGIBLE commit (one end in empty space) is not captured', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'ground' }), RAY) // empty space
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerDown(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY) // commit, one end not on geometry

    expect(tool.capturesKey('5')).toBe(false)
    pressKey(tool, '5')
    expect((tool as unknown as { typed: string }).typed).toBe('')
  })

  it('a bare letter cannot OPEN the buffer, but is accepted once a digit has opened it', () => {
    const { scene } = makeWasmScene()
    const { tool } = measureEligible(scene)

    expect(tool.capturesKey('m')).toBe(false)
    pressKey(tool, '5')
    expect(tool.capturesKey('m')).toBe(true)
  })

  it('idle "5" then Enter after a real 2m measurement arms the rescale confirmation from cold idle', () => {
    const { scene } = makeWasmScene()
    const { tool, onRescaleArmed } = measureEligible(scene)

    pressKey(tool, '5')
    pressKey(tool, 'Enter')

    expect(onRescaleArmed).toHaveBeenCalledWith({
      currentDistance: 2,
      typedDistance: 5,
      factor: 2.5,
      anchor: [0, 0, 0],
    })
    const stage = (tool as unknown as { stage: { kind: string; fromRecall?: boolean } }).stage
    expect(stage.kind).toBe('pendingRescale')
    expect(stage.fromRecall).toBe(true)
  })

  it('cancelRescale on a recalled arm creates nothing, restores the frozen reading, and keeps the recall usable', () => {
    const { scene, guideLines, guidePoints } = makeWasmScene()
    const { tool, onGuideCreated, onMeasurement, onRescaleArmed } = measureEligible(scene)

    pressKey(tool, '5')
    pressKey(tool, 'Enter')
    tool.cancelRescale()

    expect(guideLines.length).toBe(0)
    expect(guidePoints.length).toBe(0)
    expect(onGuideCreated).not.toHaveBeenCalled()
    const last = onMeasurement.mock.calls[onMeasurement.mock.calls.length - 1]
    expect(last).toEqual([formatLength(2), { frozen: true }])

    // The recall survives — typing and confirming again re-arms it.
    pressKey(tool, '5')
    pressKey(tool, 'Enter')
    expect(onRescaleArmed).toHaveBeenCalledTimes(2)
  })

  it('confirmRescale on a recalled arm applies the factor and clears the recall', () => {
    const { scene } = makeWasmScene()
    const { tool } = measureEligible(scene)

    pressKey(tool, '5')
    pressKey(tool, 'Enter')
    tool.confirmRescale()

    expect(scene.rescale_document).toHaveBeenCalledWith(2.5)
    expect(tool.capturesKey('5')).toBe(false)
  })

  it('forgetRecall clears the recall and blanks the readout', () => {
    const { scene } = makeWasmScene()
    const { tool, onMeasurement } = measureEligible(scene)

    tool.forgetRecall()

    expect(tool.capturesKey('5')).toBe(false)
    const last = onMeasurement.mock.calls[onMeasurement.mock.calls.length - 1]
    expect(last).toEqual(['', { frozen: false }])
  })

  it('starting a new gesture clears the old recall — aborting the new one does not resurrect it', () => {
    const { scene } = makeWasmScene()
    const { tool } = measureEligible(scene)

    tool.onPointerDown(makeSnap({ x: 5, y: 5, z: 0, kind: 'ground' }), RAY) // a fresh first click
    pressKey(tool, 'Escape') // abort the new gesture

    expect(tool.capturesKey('5')).toBe(false)
  })

  it('idle Escape with an open typed buffer clears the buffer but keeps the recall; a second Escape proceeds normally', () => {
    const { scene } = makeWasmScene()
    const { tool, onMeasurement } = measureEligible(scene)

    pressKey(tool, '5')
    pressKey(tool, 'Escape')

    const afterFirstEscape = onMeasurement.mock.calls[onMeasurement.mock.calls.length - 1]
    expect(afterFirstEscape).toEqual([formatLength(2), { frozen: true }])
    expect(tool.capturesKey('5')).toBe(true) // recall still there

    pressKey(tool, 'Escape') // buffer now empty — ordinary idle Escape (no plane lock set)
    const afterSecondEscape = onMeasurement.mock.calls[onMeasurement.mock.calls.length - 1]
    expect(afterSecondEscape).toEqual(['', { frozen: false }])
    expect(tool.capturesKey('5')).toBe(false) // the plain cancel() dropped the recall too
  })

  it('capturesKey is true for every non-idle stage regardless of key (regression guard)', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    expect(tool.capturesKey('m')).toBe(true) // parallel
    tool.cancel()

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    expect(tool.capturesKey('m')).toBe(true) // measure
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '3') // live-arm, both ends on geometry

    expect(tool.capturesKey('m')).toBe(true) // pendingRescale
  })

  it('the existing live-arm path still sets fromRecall: false, and cancelRescale still drops the fallback guide point (regression guard)', () => {
    const { scene, guidePoints } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '3')

    const stage = (tool as unknown as { stage: { kind: string; fromRecall?: boolean } }).stage
    expect(stage.kind).toBe('pendingRescale')
    expect(stage.fromRecall).toBe(false)

    tool.cancelRescale()

    expect(guidePoints.length).toBe(1)
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
  })

  // Fix 1: forgetRecall() must not act while a rescale confirmation is
  // already armed — an Undo/Redo/explicit-delete keystroke doesn't route
  // through the dialog's own Escape handling, so it can reach the tool while
  // "resize the model?" is still showing. Without the guard, this would blank
  // the widget out from under the still-open dialog, and (fromRecall
  // specifically) leave Cancel unable to restore the frozen original reading
  // since `_recall` was already cleared.
  it('forgetRecall is a no-op while a RECALLED rescale confirmation is armed (Fix 1) — cancelRescale afterward still restores the frozen original reading', () => {
    const { scene } = makeWasmScene()
    const { tool, onMeasurement } = measureEligible(scene)

    pressKey(tool, '5')
    pressKey(tool, 'Enter') // arms pendingRescale, fromRecall: true
    const callsBefore = onMeasurement.mock.calls.length

    tool.forgetRecall()

    const stage = (tool as unknown as { stage: { kind: string; fromRecall?: boolean } }).stage
    expect(stage.kind).toBe('pendingRescale') // untouched by the stray call
    expect(stage.fromRecall).toBe(true)
    expect(onMeasurement.mock.calls.length).toBe(callsBefore) // no readout change
    expect(tool.capturesKey('m')).toBe(true) // still fully armed

    // Without the fix, `_recall` would already be null here, and Cancel's
    // fromRecall branch would read `null` and skip restoring the reading —
    // leaving the widget permanently blank instead of showing 2 m again.
    tool.cancelRescale()
    const last = onMeasurement.mock.calls[onMeasurement.mock.calls.length - 1]
    expect(last).toEqual([formatLength(2), { frozen: true }])
  })

  it('forgetRecall is a no-op while a LIVE-gesture rescale confirmation is armed (Fix 1)', () => {
    const { scene, guidePoints } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '3') // live arm, fromRecall: false

    tool.forgetRecall()

    const stage = (tool as unknown as { stage: { kind: string; fromRecall?: boolean } }).stage
    expect(stage.kind).toBe('pendingRescale') // untouched
    expect(stage.fromRecall).toBe(false)

    // The fallback commit (createGuidesAtArm etc.) still works unaffected.
    tool.cancelRescale()
    expect(guidePoints.length).toBe(1)
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
  })

  // Fix 2: idle arrow keys must not silently interleave with an open
  // retroactive-rescale typed buffer — the buffer owns Enter/digit/unit-
  // suffix/Backspace exclusively while it's open, and an arrow key is a
  // harmless no-op instead of toggling `idlePlaneLock` underneath it.
  it('an arrow key while a typed buffer is open is a harmless no-op (Fix 2) — buffer and idlePlaneLock both unchanged', () => {
    const { scene } = makeWasmScene()
    const { tool } = measureEligible(scene)

    pressKey(tool, '5') // opens the buffer
    pressKey(tool, 'ArrowRight')

    expect((tool as unknown as { typed: string }).typed).toBe('5')
    expect((tool as unknown as { idlePlaneLock: 0 | 1 | 2 | null }).idlePlaneLock).toBeNull()
  })

  it('regression: an arrow key at idle with NO typed buffer open still locks idlePlaneLock normally (Fix 2)', () => {
    const { scene } = makeWasmScene()
    const { tool } = measureEligible(scene) // recall present, but buffer NOT open

    pressKey(tool, 'ArrowRight')

    expect((tool as unknown as { idlePlaneLock: 0 | 1 | 2 | null }).idlePlaneLock).toBe(0)
    expect((tool as unknown as { typed: string }).typed).toBe('')
  })
})

// Shop-mode playtest finding 2 (CRITICAL, contract violation): Shop Mode's
// permanent measure-only mode — distinct from the transient Ctrl/Cmd
// suppression (`createGuides`/`setGuideCreationSuppressed`) covered
// elsewhere in this file.
describe('TapeMeasureTool — measureOnly (shop-mode playtest finding 2)', () => {
  it('measure mode, empty-space endpoint: readout completes but NO guide point/line commits', () => {
    const { scene, guidePoints, guideLines } = makeWasmScene()
    const { tool, onGuideCreated, onMeasurement } = makeTool(scene, { measureOnly: true })

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY) // empty space (kind: 'ground')
    tool.onPointerMove(makeSnap({ x: 3, y: 0, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 3, y: 0, z: 0 }), RAY) // commit, still empty space

    expect(guidePoints.length).toBe(0)
    expect(guideLines.length).toBe(0)
    expect(onGuideCreated).not.toHaveBeenCalled()
    // The readout still shows the real distance — measuring works, only the
    // guide commit is suppressed.
    expect(onMeasurement).toHaveBeenCalledWith(formatLength(3), { frozen: false })
  })

  it('parallel-guide mode (first click on an edge): commits nothing either', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene, { measureOnly: true })

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    tool.onPointerMove(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY) // commit

    expect(guideLines.length).toBe(0)
    expect(onGuideCreated).not.toHaveBeenCalled()
  })

  it('measuring between two REAL points still arms the rescale confirmation (unrelated to guide creation) — ShopApp auto-declines it, never confirms', () => {
    // Not itself part of the contract (confirmPendingRescale is never
    // called in Shop Mode — see Viewport.tsx's confirmPendingRescale/
    // cancelPendingRescale doc), but pins that measureOnly doesn't
    // interfere with the arm signal ShopApp's auto-decline depends on.
    const { scene } = makeWasmScene()
    const { tool, onRescaleArmed } = makeTool(scene, { measureOnly: true })

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool, '3')

    expect(onRescaleArmed).toHaveBeenCalledTimes(1)
    // Declining it (ShopApp's handleRescaleArmed) falls back to the normal
    // guide-point commit the typed distance would have produced — still
    // suppressed by measureOnly.
    const { scene: scene2, guidePoints } = makeWasmScene()
    const { tool: tool2 } = makeTool(scene2, { measureOnly: true })
    tool2.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'endpoint' }), RAY)
    tool2.onPointerMove(makeSnap({ x: 2, y: 0, z: 0, kind: 'endpoint' }), RAY)
    typeAndEnter(tool2, '3')
    tool2.cancelRescale()
    expect(guidePoints.length).toBe(0)
  })

  it('measureOnly false (every editor call site, including the default) keeps creating guides exactly as before', () => {
    const { scene, guidePoints } = makeWasmScene()
    const { tool, onGuideCreated } = makeTool(scene) // no opts — measureOnly defaults false
    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
    tool.onPointerMove(makeSnap({ x: 3, y: 0, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 3, y: 0, z: 0 }), RAY)
    expect(guidePoints.length).toBe(1)
    expect(onGuideCreated).toHaveBeenCalledTimes(1)
  })
})

// Shop-mode playtest finding 3: the touch anchor-marker seam.
describe('TapeMeasureTool — onGesturePoint (shop-mode playtest finding 3)', () => {
  it('fires [p0] on the first click, then [p0, p1] on commit (measure mode)', () => {
    const { scene } = makeWasmScene()
    const points: (readonly [number, number, number][])[] = []
    const onGesturePoint = vi.fn((p: readonly [number, number, number][]) => points.push(p))
    const { tool } = makeTool(scene, { onGesturePoint })

    tool.onPointerDown(makeSnap({ x: 1, y: 2, z: 0 }), RAY)
    expect(onGesturePoint).toHaveBeenCalledTimes(1)
    expect(points[0]).toEqual([[1, 2, 0]])

    tool.onPointerMove(makeSnap({ x: 4, y: 2, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 4, y: 2, z: 0 }), RAY) // commit
    expect(onGesturePoint).toHaveBeenCalledTimes(2)
    expect(points[1]).toEqual([[1, 2, 0], [4, 2, 0]])
  })

  it('a fresh gesture after a commit clears back to a single point — not appended to the old pair', () => {
    const { scene } = makeWasmScene()
    const points: (readonly [number, number, number][])[] = []
    const onGesturePoint = vi.fn((p: readonly [number, number, number][]) => points.push(p))
    const { tool } = makeTool(scene, { onGesturePoint })

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
    tool.onPointerMove(makeSnap({ x: 1, y: 0, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 1, y: 0, z: 0 }), RAY) // commit #1: [p0, p1]

    tool.onPointerDown(makeSnap({ x: 9, y: 9, z: 0 }), RAY) // new gesture's first click
    expect(points.at(-1)).toEqual([[9, 9, 0]])
  })

  it('fires regardless of measureOnly — purely visual, independent of whether a guide actually commits', () => {
    const { scene } = makeWasmScene()
    const onGesturePoint = vi.fn()
    const { tool } = makeTool(scene, { measureOnly: true, onGesturePoint })

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
    tool.onPointerMove(makeSnap({ x: 3, y: 0, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 3, y: 0, z: 0 }), RAY)

    expect(onGesturePoint).toHaveBeenCalledTimes(2)
    expect(onGesturePoint).toHaveBeenLastCalledWith([[0, 0, 0], [3, 0, 0]])
  })

  it('the edge point for parallel-guide mode is the tapped edge point, and commit reports the offset origin', () => {
    const { scene } = makeWasmScene()
    const points: (readonly [number, number, number][])[] = []
    const onGesturePoint = vi.fn((p: readonly [number, number, number][]) => points.push(p))
    const { tool } = makeTool(scene, { onGesturePoint })

    tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    expect(points[0]).toEqual([[1, 0, 0]])

    tool.onPointerMove(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY) // commit
    expect(points[1].length).toBe(2)
    expect(points[1][0]).toEqual([1, 0, 0])
  })

  it('defaults to a no-op — every editor call site (which never passes it) is unaffected', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene) // no onGesturePoint
    expect(() => {
      tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
      tool.onPointerMove(makeSnap({ x: 1, y: 0, z: 0 }), RAY)
      tool.onPointerDown(makeSnap({ x: 1, y: 0, z: 0 }), RAY)
    }).not.toThrow()
  })

  // Adversarial-review finding 3 (MAJOR): `cancel()` — a mid-gesture Esc, or
  // `onDocumentReset()` (a doc swap while Tape Measure stays the active
  // tool) — never fired `OnGesturePoint`, leaving the last-armed marker(s)
  // pointing at world coordinates a swapped/reset document may no longer
  // mean anything against.
  it('cancel() clears a mid-gesture single point back to empty', () => {
    const { scene } = makeWasmScene()
    const onGesturePoint = vi.fn()
    const { tool } = makeTool(scene, { onGesturePoint })

    tool.onPointerDown(makeSnap({ x: 1, y: 2, z: 0 }), RAY) // arms [p0]
    expect(onGesturePoint).toHaveBeenLastCalledWith([[1, 2, 0]])

    tool.cancel()
    expect(onGesturePoint).toHaveBeenLastCalledWith([])
  })

  it('onDocumentReset() (a doc swap while this tool stays active) also clears', () => {
    const { scene } = makeWasmScene()
    const onGesturePoint = vi.fn()
    const { tool } = makeTool(scene, { onGesturePoint })

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
    tool.onPointerMove(makeSnap({ x: 1, y: 0, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 1, y: 0, z: 0 }), RAY) // commit — [p0, p1]
    onGesturePoint.mockClear()

    tool.onDocumentReset()
    expect(onGesturePoint).toHaveBeenLastCalledWith([])
  })

  it('a genuine commit does NOT clear — the markers persist alongside the frozen readout', () => {
    const { scene } = makeWasmScene()
    const onGesturePoint = vi.fn()
    const { tool } = makeTool(scene, { onGesturePoint })

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
    tool.onPointerMove(makeSnap({ x: 1, y: 0, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 1, y: 0, z: 0 }), RAY) // commit

    // The commit's own [p0, p1] firing is the LAST call — nothing after it
    // (in particular no trailing `[]`) came from the internal
    // `_resetToIdle('freeze')` the commit path ends with.
    expect(onGesturePoint).toHaveBeenLastCalledWith([[0, 0, 0], [1, 0, 0]])
  })
})

describe('TapeMeasureTool — Shop Mode (measure-only) parts flow', () => {
  const edgeSnap = (x: number, y: number, z: number): Snap =>
    makeSnap({ kind: 'on-edge', x, y, z, object: 5n, element: 9n })
  const stageKind = (tool: TapeMeasureTool): string =>
    (tool as unknown as { stage: { kind: string } }).stage.kind

  it('measureOnly forces straight point-to-point measure on an edge tap (no parallel guide)', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool, onMeasurement } = makeTool(scene, { measureOnly: true })
    // An edge snap WOULD start parallel-guide mode in the editor; measure-only
    // Shop Mode instead anchors a measurement (shop-mode playtest: parts-only).
    tool.onPointerDown(edgeSnap(0, 0, 0), RAY)
    expect(stageKind(tool)).toBe('measure')
    tool.onPointerDown(edgeSnap(2, 0, 0), RAY)
    expect(onMeasurement).toHaveBeenCalled()
    expect(guideLines).toEqual([]) // measure-only never commits a guide
  })

  it('exposes committed endpoints and re-measures from the other on beginMoveEndpoint', () => {
    const { scene } = makeWasmScene()
    const onGesturePoint = vi.fn()
    const { tool } = makeTool(scene, { measureOnly: true, onGesturePoint })

    expect(tool.getMovableEndpoints()).toBeNull() // nothing to move yet

    tool.onPointerDown(edgeSnap(0, 0, 0), RAY)
    tool.onPointerDown(edgeSnap(2, 0, 0), RAY)

    const ends = tool.getMovableEndpoints()
    expect(ends).not.toBeNull()
    expect(ends!.points[0]).toEqual([0, 0, 0])
    expect(ends!.points[1]).toEqual([2, 0, 0])

    // Grab endpoint 1 → the measure re-anchors at endpoint 0 (the fixed one).
    tool.beginMoveEndpoint(1)
    expect(stageKind(tool)).toBe('measure')
    expect(onGesturePoint).toHaveBeenLastCalledWith([[0, 0, 0]])

    // Placing the moved endpoint commits a NEW measurement from the fixed one.
    tool.onPointerDown(edgeSnap(0, 3, 0), RAY)
    const moved = tool.getMovableEndpoints()
    expect(moved!.points[0]).toEqual([0, 0, 0])
    expect(moved!.points[1]).toEqual([0, 3, 0])
  })

  it('exposes the IN-PROGRESS single point and relocates it (not a second point)', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene, { measureOnly: true })
    // One point placed → in-progress measurement; the single point is movable.
    tool.onPointerDown(edgeSnap(0, 0, 0), RAY)
    const ends = tool.getMovableEndpoints()
    expect(ends).not.toBeNull()
    expect(ends!.points.length).toBe(1)
    expect(ends!.points[0]).toEqual([0, 0, 0])
    // Grabbing it clears back to idle so the loupe's release RE-PLACES p0
    // rather than dropping a second point and completing a measurement.
    tool.beginMoveEndpoint(0)
    expect(tool.getMovableEndpoints()).toBeNull()
    tool.onPointerDown(edgeSnap(5, 0, 0), RAY)
    const relocated = tool.getMovableEndpoints()
    expect(relocated!.points.length).toBe(1)
    expect(relocated!.points[0]).toEqual([5, 0, 0])
  })

  it('cancel() drops the movable endpoints (tap-off clears the measurement)', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene, { measureOnly: true })
    tool.onPointerDown(edgeSnap(0, 0, 0), RAY)
    tool.onPointerDown(edgeSnap(2, 0, 0), RAY)
    expect(tool.getMovableEndpoints()).not.toBeNull()
    tool.cancel()
    expect(tool.getMovableEndpoints()).toBeNull()
  })
})


describe('TapeMeasureTool — a clicked distance is exactly the displayed distance', () => {
  // These pin the Exact digits (9.399 mm); the default mm rounding is coarser.
  beforeAll(() => setPrecision('exact', 'mm'))
  afterAll(() => setPrecision(DEFAULT_PRECISION.mm, 'mm'))
  const prev = getLengthUnit()
  const P = { x: 0.0093987, y: 0.0037873 } // |P| = 10.133 mm, shows "10.133 mm"

  function measure(kind: string, typed: string | null) {
    const { scene, guidePoints } = makeWasmScene()
    const { tool, onMeasurement } = makeTool(scene)
    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'ground' }), RAY)
    const s = makeSnap({ ...P, z: 0, kind })
    tool.onPointerMove(s, RAY)
    if (typed === null) tool.onPointerDown(s, RAY)
    else typeAndEnter(tool, typed)
    return { guidePoints, onMeasurement }
  }

  it('a free-space measure click drops the guide point at the shown distance, same as typing it', () => {
    setLengthUnit('mm')
    try {
      const clicked = measure('ground', null)
      expect(clicked.onMeasurement).toHaveBeenCalledWith('10.133 mm', expect.anything())
      expect(clicked.guidePoints).toEqual(measure('ground', '10.133').guidePoints)
      expect(Math.hypot(clicked.guidePoints[0][0], clicked.guidePoints[0][1])).toBeCloseTo(10.133 * 0.001, 15)
    } finally {
      setLengthUnit(prev)
    }
  })

  it('a measure click onto real geometry reports that point exactly (no guide, no rounding)', () => {
    setLengthUnit('mm')
    try {
      const points: [number, number, number][][] = []
      const { scene } = makeWasmScene()
      const { tool } = makeTool(scene, { onGesturePoint: (p) => points.push([...p]) })
      tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, kind: 'ground' }), RAY)
      const s = makeSnap({ ...P, z: 0, kind: 'endpoint' })
      tool.onPointerMove(s, RAY)
      tool.onPointerDown(s, RAY)
      expect(points[points.length - 1][1]).toEqual([P.x, P.y, 0])
    } finally {
      setLengthUnit(prev)
    }
  })

  it('a free parallel-guide click lands at the shown offset, same as typing it; an endpoint cursor keeps its offset', () => {
    setLengthUnit('mm')
    try {
      const run = (kind: string, typed: string | null) => {
        const { scene, guideLines } = makeWasmScene()
        const { tool } = makeTool(scene)
        tool.onPointerDown(makeSnap({ x: 0.05, y: 0, z: 0, kind: 'on-axis', direction: [1, 0, 0] }), RAY)
        const s = makeSnap({ x: 0.05, y: 0.0123456, z: 0, kind })
        tool.onPointerMove(s, RAY)
        if (typed === null) tool.onPointerDown(s, RAY)
        else typeAndEnter(tool, typed)
        return guideLines[0]
      }
      const clicked = run('ground', null)
      expect(clicked).toEqual(run('ground', '12.346'))
      expect(clicked[1]).toBeCloseTo(12.346 * 0.001, 15)
      expect(run('endpoint', null)[1]).toBeCloseTo(0.0123456, 15)
    } finally {
      setLengthUnit(prev)
    }
  })
})

// #51b: where edges of two separate Objects pass through each other, the
// engine offers the crossing as an `intersection` snap carrying the first
// edge's provenance (and the second edge's, which the tool does not read).
// It reaches Tape Measure through the ordinary snap pipeline, so the tool
// starts from it like any other point on an edge.
describe('TapeMeasureTool — starts from an edge-crossing snap (#51b)', () => {
  // The reported two-box case: obj_9's top-back edge (along +X) crosses
  // obj_7's front-left vertical edge here.
  const CROSSING: [number, number, number] = [0.5001, 0.0714, 0.1826]
  const CROSSING_XYZ = () => ({ x: CROSSING[0], y: CROSSING[1], z: CROSSING[2] })
  const crossingSnap = (): Snap =>
    makeSnap({
      x: CROSSING[0], y: CROSSING[1], z: CROSSING[2],
      kind: 'intersection', elementKind: 'edge', object: 9n, element: 3n,
    })

  it('measures from the crossing', () => {
    const { scene } = makeWasmScene()
    const points: (readonly [number, number, number][])[] = []
    const onGesturePoint = vi.fn((p: readonly [number, number, number][]) => points.push(p))
    const { tool, onMeasurement } = makeTool(scene, { measureOnly: true, onGesturePoint })

    tool.onPointerDown(crossingSnap(), RAY)
    expect(points[0]).toEqual([CROSSING])

    // obj_7's top corner straight above the crossing.
    const top = makeSnap({ x: CROSSING[0], y: CROSSING[1], z: 0.5, kind: 'endpoint' })
    tool.onPointerMove(top, RAY)
    tool.onPointerDown(top, RAY)
    expect(points[1]).toEqual([CROSSING, [CROSSING[0], CROSSING[1], 0.5]])
    expect(onMeasurement).toHaveBeenCalledWith(formatLength(0.5 - CROSSING[2]), { frozen: false })
  })

  it('in the editor, measures from the crossing too instead of starting a parallel guide', () => {
    const { scene } = makeWasmScene()
    const points: (readonly [number, number, number][])[] = []
    const onGesturePoint = vi.fn((p: readonly [number, number, number][]) => points.push(p))
    const { tool, onGuideCreated, onMeasurement } = makeTool(scene, { onGesturePoint })

    tool.onPointerDown(crossingSnap(), RAY)
    // The crossed edge is never looked up: the crossing is a point.
    expect(scene.edge_endpoints).not.toHaveBeenCalled()
    expect(points[0]).toEqual([CROSSING])
    expect(tool.statusHint()).toMatch(/^Click the second point to read the distance/)

    const top = makeSnap({ x: CROSSING[0], y: CROSSING[1], z: 0.5, kind: 'endpoint' })
    tool.onPointerMove(top, RAY)
    tool.onPointerDown(top, RAY)
    expect(points[1]).toEqual([CROSSING, [CROSSING[0], CROSSING[1], 0.5]])
    expect(onMeasurement).toHaveBeenCalledWith(formatLength(0.5 - CROSSING[2]), { frozen: false })
    expect(onGuideCreated).not.toHaveBeenCalled()
  })

  it('a crossing of sketch edges measures from the point as well', () => {
    const { scene } = makeWasmScene()
    const points: (readonly [number, number, number][])[] = []
    const onGesturePoint = vi.fn((p: readonly [number, number, number][]) => points.push(p))
    const { tool } = makeTool(scene, { onGesturePoint })

    tool.onPointerDown(makeSnap({ x: 1, y: 2, z: 0, kind: 'intersection', elementKind: 'sketch-edge', sketch: 4n, element: 1n }), RAY)
    expect(scene.sketch_edge_endpoints).not.toHaveBeenCalled()
    expect(points[0]).toEqual([[1, 2, 0]])
    expect(tool.statusHint()).toMatch(/^Click the second point to read the distance/)
  })

  it('a plain edge next to the crossing still starts a parallel guide', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)

    tool.onPointerDown(makeSnap({ ...CROSSING_XYZ(), kind: 'on-edge', elementKind: 'edge', object: 9n, element: 3n }), RAY)
    expect(scene.edge_endpoints).toHaveBeenCalledWith(9n, 3n)
    expect(tool.statusHint()).toMatch(/^Click to place the parallel guide/)
  })

  it('hovering a crossing says the click measures from it; moving off it restores the plain hint', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)
    const idle = 'Click a point to measure from — or click an edge to drop a parallel guide.'

    expect(tool.statusHint()).toBe(idle)
    tool.onPointerMove(crossingSnap(), RAY)
    expect(tool.statusHint()).toBe('Click to measure from the crossing.')
    tool.onPointerMove(makeSnap({ ...CROSSING_XYZ(), kind: 'on-edge', elementKind: 'edge', object: 9n, element: 3n }), RAY)
    expect(tool.statusHint()).toBe(idle)
    tool.onPointerMove(crossingSnap(), RAY)
    tool.onPointerMove(null, RAY)
    expect(tool.statusHint()).toBe(idle)
  })

  // Where an edge of one Object passes THROUGH a face of another (a panel
  // set into a wall), the snap is an Intersection too, carrying the edge as
  // its provenance — but the person sees an edge meeting a face, not two
  // edges crossing, and the hint says so.
  const pierceSnap = (): Snap => makeSnap({ ...crossingSnap(), piercesFace: true })

  it('hovering where an edge pierces a face names the face in the hint', () => {
    const { scene } = makeWasmScene()
    const { tool } = makeTool(scene)
    const idle = 'Click a point to measure from — or click an edge to drop a parallel guide.'

    tool.onPointerMove(pierceSnap(), RAY)
    expect(tool.statusHint()).toBe('Click to measure from where the edge meets the face.')
    // Back to an edge × edge crossing: the plain crossing wording.
    tool.onPointerMove(makeSnap({ ...crossingSnap(), piercesFace: false }), RAY)
    expect(tool.statusHint()).toBe('Click to measure from the crossing.')
    tool.onPointerMove(pierceSnap(), RAY)
    tool.onPointerMove(null, RAY)
    expect(tool.statusHint()).toBe(idle)
  })

  it('a click where an edge pierces a face measures from the point, not a guide off the edge', () => {
    const { scene } = makeWasmScene()
    const points: (readonly [number, number, number][])[] = []
    const onGesturePoint = vi.fn((p: readonly [number, number, number][]) => points.push(p))
    const { tool } = makeTool(scene, { onGesturePoint })

    tool.onPointerMove(pierceSnap(), RAY)
    tool.onPointerDown(pierceSnap(), RAY)
    expect(scene.edge_endpoints).not.toHaveBeenCalled()
    expect(points[0]).toEqual([CROSSING])
    expect(tool.statusHint()).toMatch(/^Click the second point to read the distance/)
    // Mid-gesture the idle crossing hint is gone, whatever the cursor is over.
    tool.onPointerMove(pierceSnap(), RAY)
    expect(tool.statusHint()).not.toContain('where the edge meets the face')
  })
})

// P5 (D3-04): after a parallel guide commits, retyping a distance corrects it
// until the next click; digits never fall through to the tool shortcuts (1-6).
describe('TapeMeasureTool — retype after a parallel guide commits (P5 / D3-04)', () => {
  function placeParallelGuide() {
    const { scene, guideLines } = makeWasmScene()
    const made = makeTool(scene)
    made.tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    made.tool.onPointerMove(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY)
    made.tool.onPointerDown(makeSnap({ x: 1, y: 0.5, z: 0 }), RAY)
    expect(guideLines.length).toBe(1)
    return { ...made, scene, guideLines }
  }

  it.each(['1', '3', '6', '.'])('captures %s right after the guide is placed', (k) => {
    const { tool } = placeParallelGuide()
    expect(tool.capturesKey(k)).toBe(true)
  })

  it('typing 2.5 then Enter applies a 2.5 m offset to the committed guide', () => {
    const { tool, scene, guideLines } = placeParallelGuide()
    typeAndEnter(tool, '2.5')
    const last = guideLines[guideLines.length - 1]
    // Ruling 4: the retype takes back its own guide (one scene_undo), then re-commits.
    expect((scene as unknown as { scene_undo: ReturnType<typeof vi.fn> }).scene_undo).toHaveBeenCalledTimes(1)
    expect(guideLines.length).toBe(2) // the original add, plus ONE add for the new value
    expect(last[1]).toBeCloseTo(2.5, 9) // edge at y=0 -> offset 2.5 along +Y
  })
})

describe('TapeMeasureTool — retype after an axis-parallel guide commits (P5 / D3-04)', () => {
  it('captures a digit after the guide is placed from an axis', () => {
    const { scene, guideLines } = makeWasmScene()
    const { tool } = makeTool(scene)
    tool.onPointerDown(makeSnap({ x: 2, y: 0, z: 0, kind: 'on-axis', direction: [1, 0, 0] }), RAY)
    tool.onPointerMove(makeSnap({ x: 2, y: 1, z: 0 }), RAY)
    tool.onPointerDown(makeSnap({ x: 2, y: 1, z: 0 }), RAY)
    expect(guideLines.length).toBe(1)
    expect(tool.capturesKey('3')).toBe(true)
  })
})

// Track T tests (D9, D18, D22): written first, they fail on the base.
describe('TapeMeasureTool — guide recall window (track T / D9 D18 D22)', () => {
  function placeGuide(offsetY: number) {
    const { scene, guideLines } = makeWasmScene()
    const made = makeTool(scene)
    made.tool.onPointerDown(
      makeSnap({ x: 1, y: 0, z: 0, kind: 'on-edge', elementKind: 'edge', object: 7n, element: 3n }),
      RAY,
    )
    made.tool.onPointerMove(makeSnap({ x: 1, y: offsetY, z: 0 }), RAY)
    made.tool.onPointerDown(makeSnap({ x: 1, y: offsetY, z: 0 }), RAY)
    expect(guideLines.length).toBe(1)
    return { ...made, scene, guideLines }
  }

  it('D9: a recalled guide alone is not an armed gesture, yet retype still works until the next click', () => {
    const { tool, scene, guideLines } = placeGuide(0.5)
    expect(tool.hasArmedGesture()).toBe(false)
    expect(tool.capturesKey('3')).toBe(true)
    typeAndEnter(tool, '2.5')
    expect((scene as unknown as { scene_undo: ReturnType<typeof vi.fn> }).scene_undo).toHaveBeenCalledTimes(1)
    expect(guideLines.length).toBe(2)
    expect(guideLines[guideLines.length - 1][1]).toBeCloseTo(2.5, 9)
  })

  it('D9: a typed digit in the recall window does arm the gesture (Escape precedence)', () => {
    const { tool } = placeGuide(0.5)
    tool.onKey({ key: '3', preventDefault: () => { /* no-op */ } } as unknown as KeyboardEvent)
    expect(tool.hasArmedGesture()).toBe(true)
  })

  it('D18: the click that ends the recall window clears the typed buffer', () => {
    const { tool } = placeGuide(0.5)
    tool.onKey({ key: '5', preventDefault: () => { /* no-op */ } } as unknown as KeyboardEvent)
    expect((tool as unknown as { typed: string }).typed).toBe('5')
    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
    expect((tool as unknown as { typed: string }).typed).toBe('')
  })

  it('D22: an offset below the shared MAKING_TOL (4e-6 m) does not arm retype', () => {
    expect(4e-6).toBeLessThan(MAKING_TOL)
    const { tool } = placeGuide(4e-6)
    expect(tool.capturesKey('3')).toBe(false)
  })

  it('D22: an offset above MAKING_TOL (2e-5 m) still arms retype', () => {
    const { tool } = placeGuide(2e-5)
    expect(tool.capturesKey('3')).toBe(true)
  })
})
