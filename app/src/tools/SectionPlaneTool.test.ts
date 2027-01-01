/**
 * SectionPlaneTool unit tests. Mirrors the fake-WasmScene pattern used by
 * PushPullTool.test.ts/CircleTool.test.ts.
 *
 * The offsetting-gesture tests need rays that are NOT parallel to the
 * section plane's normal (`projectRayOntoAxis` is degenerate for a
 * perfectly axis-parallel ray — the same accepted limitation
 * PushPullTool's own axis-drag has). `rayThroughZ` below is a fixed-
 * direction family of rays, each of which passes exactly through the world
 * point (0, 0, z) — algebraically verified in its own comment — so a
 * section plane at origin [0,0,0]/normal [0,0,1] sees a clean, predictable
 * axis-projected distance of exactly `z` for `rayThroughZ(z)`.
 */
import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { SectionPlaneTool, OFFSET_DRAG_THRESHOLD_M } from './SectionPlaneTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import type { SectionPlane } from '../viewport/sectionManager'
import type { SectionWidgetCoverage } from '../viewport/SceneRenderer'
import { worldPerPixelPerspective, worldPerPixelOrtho } from '../viewport/math'

/** Fixed ray direction: 45° between -X and -Z, deliberately not parallel to
 * the [0,0,1] test plane's normal. */
const DIR: [number, number, number] = [-Math.SQRT1_2, 0, -Math.SQRT1_2]

/** A ray whose closest approach to the world Z axis (through the origin)
 * lands at exactly world Z = `z`, for the fixed `DIR` above. Also passes
 * exactly through the point (0, 0, z) itself, so it intersects the
 * `z=0`-normal test plane's own family predictably as `z` varies. */
function rayThroughZ(z: number): Ray {
  return { origin: [3, 0, z], direction: DIR }
}

function makeSnap(overrides: Partial<Snap> = {}): Snap {
  return { x: 0, y: 0, z: 0, kind: 'ground', ...overrides }
}

function makeWasmScene(faceNormal: [number, number, number] = [0, 0, 1]): WasmScene {
  return {
    face_plane: vi.fn(() => new Float64Array([0, 0, 0, faceNormal[0], faceNormal[1], faceNormal[2]])),
  } as unknown as WasmScene
}

/** Symmetric, origin-centered coverage — matches the old `widgetHalfExtent`
 * default for the tests that only care about a square hit region. */
function symmetricCoverage(halfExtent: number): SectionWidgetCoverage {
  return { halfU: halfExtent, halfV: halfExtent, offsetU: 0, offsetV: 0 }
}

function makeTool(opts: {
  scene?: WasmScene
  currentPlane?: SectionPlane | null
  widgetCoverage?: SectionWidgetCoverage | null
} = {}) {
  const scene = opts.scene ?? makeWasmScene()
  const preview = new THREE.Group()
  let currentPlane = opts.currentPlane ?? null
  const onPlace = vi.fn()
  const onOffsetPreview = vi.fn()
  const onOffsetCommit = vi.fn()
  const onToggle = vi.fn()
  const onDelete = vi.fn()
  const onCancelOffset = vi.fn()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const widgetCoverage = opts.widgetCoverage === undefined ? symmetricCoverage(10) : opts.widgetCoverage
  const tool = new SectionPlaneTool(
    scene,
    preview,
    () => currentPlane,
    () => widgetCoverage,
    onPlace,
    onOffsetPreview,
    onOffsetCommit,
    onToggle,
    onDelete,
    onCancelOffset,
    onToast,
    onMeasurement,
  )
  return {
    tool, preview, onPlace, onOffsetPreview, onOffsetCommit, onToggle, onDelete, onCancelOffset,
    onToast, onMeasurement,
    setCurrentPlane: (p: SectionPlane | null) => { currentPlane = p },
  }
}

const GROUND_RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }

describe('SectionPlaneTool — placement', () => {
  it('clicking a face places a section coincident with + normal to it', () => {
    const scene = makeWasmScene([0, 1, 0])
    const { tool, onPlace } = makeTool({ scene })

    const snap = makeSnap({ x: 1, y: 2, z: 3, kind: 'on-face', elementKind: 'face', object: 5n, element: 6n })
    tool.onPointerDown(snap, GROUND_RAY)

    expect(onPlace).toHaveBeenCalledTimes(1)
    const [origin, normal] = onPlace.mock.calls[0]
    expect(origin).toEqual([1, 2, 3])
    expect(normal).toEqual([0, 1, 0])
  })

  it('clicking empty ground places an axis-aligned horizontal plane AT the ground (Z=0)', () => {
    const { tool, onPlace } = makeTool()

    const snap = makeSnap({ x: 4, y: -2, z: 1.5, kind: 'ground' })
    tool.onPointerDown(snap, GROUND_RAY)

    expect(onPlace).toHaveBeenCalledTimes(1)
    const [origin, normal] = onPlace.mock.calls[0]
    expect(origin).toEqual([4, -2, 0])
    expect(normal).toEqual([0, 0, 1])
  })

  it('a null snap places nothing', () => {
    const { tool, onPlace } = makeTool()
    tool.onPointerDown(null, GROUND_RAY)
    expect(onPlace).not.toHaveBeenCalled()
  })

  it('re-placing on a different face REPLACES rather than accumulating (one section at a time)', () => {
    const { tool, onPlace, setCurrentPlane } = makeTool()

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, elementKind: 'face', object: 1n, element: 1n }), GROUND_RAY)
    setCurrentPlane({ origin: [0, 0, 0], normal: [0, 0, 1], active: true })

    // A second face click, well away from the (small, origin-centered)
    // current widget, still places — it doesn't get swallowed as a
    // widget-drag arm.
    const farRay: Ray = { origin: [50, 50, 5], direction: [0, 0, -1] }
    tool.onPointerDown(makeSnap({ x: 50, y: 50, z: 0, elementKind: 'face', object: 2n, element: 2n }), farRay)

    expect(onPlace).toHaveBeenCalledTimes(2)
    expect(onPlace.mock.calls[1][0]).toEqual([50, 50, 0])
  })

  it('normalizes a non-unit face normal', () => {
    const scene = makeWasmScene([0, 0, 5])
    const { tool, onPlace } = makeTool({ scene })
    tool.onPointerDown(makeSnap({ elementKind: 'face', object: 1n, element: 1n }), GROUND_RAY)
    expect(onPlace.mock.calls[0][1]).toEqual([0, 0, 1])
  })

  it('a non-face, non-ground snap (e.g. an edge/vertex) PRESERVES its Z instead of flattening to the floor', () => {
    const { tool, onPlace } = makeTool()
    // Inference prefers a vertex/edge snap near a raised face's corner —
    // that snap has no elementKind 'face' and no kind 'ground', so its real
    // height must survive (regression: it used to collapse to Z=0).
    tool.onPointerDown(makeSnap({ x: 2, y: 3, z: 4, kind: 'endpoint' }), GROUND_RAY)
    expect(onPlace).toHaveBeenCalledTimes(1)
    const [origin, normal] = onPlace.mock.calls[0]
    expect(origin).toEqual([2, 3, 4])
    expect(normal).toEqual([0, 0, 1]) // horizontal default is acceptable for v0.3.0
  })

  it('only a genuine ground snap flattens Z to 0', () => {
    const { tool, onPlace } = makeTool()
    tool.onPointerDown(makeSnap({ x: 2, y: 3, z: 9, kind: 'ground' }), GROUND_RAY)
    expect(onPlace.mock.calls[0][0]).toEqual([2, 3, 0])
  })
})

describe('SectionPlaneTool — widget offset-drag', () => {
  const PLANE: SectionPlane = { origin: [0, 0, 0], normal: [0, 0, 1], active: true }

  it('a click on the widget arms an offset drag instead of placing', () => {
    const { tool, onPlace } = makeTool({ currentPlane: PLANE })
    tool.onPointerDown(null, rayThroughZ(0))
    expect(onPlace).not.toHaveBeenCalled()
    expect(tool.capturingInput()).toBe(true)
  })

  it('moving past the threshold previews the offset plane live, in place', () => {
    const { tool, onOffsetPreview } = makeTool({ currentPlane: PLANE })
    tool.onPointerDown(null, rayThroughZ(0)) // grab at z=0
    tool.onPointerMove(null, rayThroughZ(2)) // cursor moves to z=2

    expect(onOffsetPreview).toHaveBeenCalledTimes(1)
    const preview = onOffsetPreview.mock.calls[0][0] as SectionPlane
    expect(preview.origin[2]).toBeCloseTo(2, 6)
    expect(preview.normal).toEqual([0, 0, 1])
  })

  it('a second click past the threshold commits the sweep (not a toggle)', () => {
    const { tool, onOffsetCommit, onToggle } = makeTool({ currentPlane: PLANE })
    tool.onPointerDown(null, rayThroughZ(0))
    tool.onPointerMove(null, rayThroughZ(2))
    tool.onPointerDown(null, rayThroughZ(2))

    expect(onToggle).not.toHaveBeenCalled()
    expect(onOffsetCommit).toHaveBeenCalledTimes(1)
    const committed = onOffsetCommit.mock.calls[0][0] as SectionPlane
    expect(committed.origin[2]).toBeCloseTo(2, 6)
  })

  it('a second click UNDER the threshold toggles active instead of committing an offset', () => {
    const { tool, onOffsetCommit, onToggle } = makeTool({ currentPlane: PLANE })
    tool.onPointerDown(null, rayThroughZ(0))
    // Released at (almost) the same spot — net movement well under threshold.
    tool.onPointerDown(null, rayThroughZ(OFFSET_DRAG_THRESHOLD_M / 10))

    expect(onOffsetCommit).not.toHaveBeenCalled()
    expect(onToggle).toHaveBeenCalledTimes(1)
  })

  it('exiting the drag (Esc) reverts via onCancelOffset and returns to idle', () => {
    const { tool, onCancelOffset, onOffsetCommit, onPlace } = makeTool({ currentPlane: PLANE })
    tool.onPointerDown(null, rayThroughZ(0))
    tool.onPointerMove(null, rayThroughZ(5))
    tool.onKey({ key: 'Escape' } as KeyboardEvent)

    expect(onCancelOffset).toHaveBeenCalledTimes(1)
    expect(onOffsetCommit).not.toHaveBeenCalled()
    expect(tool.capturingInput()).toBe(false)

    // Back to idle: a plain click well away from the (still-existing)
    // widget places again rather than resuming the drag.
    const farRay: Ray = { origin: [50, 50, 5], direction: [0, 0, -1] }
    tool.onPointerDown(makeSnap({ x: 50, y: 50, elementKind: 'face', object: 1n, element: 1n }), farRay)
    expect(onPlace).toHaveBeenCalledTimes(1)
  })

  it('switching tools mid-drag (cancel()) also reverts via onCancelOffset', () => {
    const { tool, onCancelOffset } = makeTool({ currentPlane: PLANE })
    tool.onPointerDown(null, rayThroughZ(0))
    tool.onPointerMove(null, rayThroughZ(5))
    tool.cancel()
    expect(onCancelOffset).toHaveBeenCalledTimes(1)
  })

  it('typing an exact offset and pressing Enter commits that value', () => {
    const { tool, onOffsetCommit } = makeTool({ currentPlane: PLANE })
    tool.onPointerDown(null, rayThroughZ(0))
    for (const ch of '3') tool.onKey({ key: ch } as KeyboardEvent)
    tool.onKey({ key: 'Enter' } as KeyboardEvent)

    expect(onOffsetCommit).toHaveBeenCalledTimes(1)
    const committed = onOffsetCommit.mock.calls[0][0] as SectionPlane
    expect(committed.origin[2]).toBeCloseTo(3, 6)
  })

  it('a ray missing the widget rectangle falls through to placement', () => {
    const { tool, onPlace } = makeTool({ currentPlane: PLANE, widgetCoverage: symmetricCoverage(0.01) })
    // rayThroughZ(0) hits the plane at world (0,0,0) — comfortably inside a
    // half-extent of 10 but OUTSIDE a half-extent of 0.01 only if the hit
    // point itself is off-center; use a ray that hits well away from the
    // origin instead.
    const missRay: Ray = { origin: [50, 0, 3], direction: DIR }
    tool.onPointerDown(makeSnap({ x: 50, y: 0, z: 0, elementKind: 'face', object: 9n, element: 9n }), missRay)
    expect(onPlace).toHaveBeenCalledTimes(1)
  })

  it('a ray parallel to the plane (no intersection) falls through to placement', () => {
    const { tool, onPlace } = makeTool({ currentPlane: PLANE })
    const parallelRay: Ray = { origin: [0, 0, 5], direction: [1, 0, 0] } // ⊥ to normal [0,0,1]
    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0, elementKind: 'face', object: 9n, element: 9n }), parallelRay)
    expect(onPlace).toHaveBeenCalledTimes(1)
  })

  it('with no widget currently rendered (coverage null), a click on the plane falls through to placement', () => {
    // getWidgetCoverage() returning null (no rebuilt widget yet) must be
    // treated as a miss, not a crash or an accidental hit.
    const { tool, onPlace } = makeTool({ currentPlane: PLANE, widgetCoverage: null })
    tool.onPointerDown(null, rayThroughZ(0))
    expect(onPlace).not.toHaveBeenCalled() // ground snap is null here, so nothing places either — just no throw
    expect(tool.capturingInput()).toBe(false) // never armed — the widget test missed
  })

  it('an OFF-CENTER coverage rectangle (D1: uv-offset, not necessarily centered on the origin) is hit-tested at its actual position, not around the plane origin', () => {
    // For PLANE's normal [0,0,1], facePlaneBasis picks u=[0,1,0] (world +Y)
    // and v=[-1,0,0] (world -X) — so a coverage rectangle offset 20 along u
    // covers world Y ∈ [15,25], X ∈ [-5,5] (pv = -x), regardless of the
    // plane's own origin (0,0,0).
    const offCenter: SectionWidgetCoverage = { halfU: 5, halfV: 5, offsetU: 20, offsetV: 0 }
    const { tool, onPlace } = makeTool({ currentPlane: PLANE, widgetCoverage: offCenter })

    // World (3,0,0) — squarely inside the OLD origin-centered half-extent-10
    // square this coverage replaces — sits outside the new off-center
    // rectangle (pu=0, below offsetU-halfU=15), so a click there falls
    // through to placement rather than arming the drag.
    const nearOrigin: Ray = { origin: [3, 0, 5], direction: [0, 0, -1] }
    tool.onPointerDown(null, nearOrigin)
    expect(tool.capturingInput()).toBe(false)

    // World (0,20,0) — inside the off-center rectangle (pu=20, pv=0) — arms
    // the drag instead.
    const onRect: Ray = { origin: [0, 20, 5], direction: [0, 0, -1] }
    tool.onPointerDown(null, onRect)
    expect(onPlace).not.toHaveBeenCalled()
    expect(tool.capturingInput()).toBe(true)
  })

  it('an armed offset whose SECOND click MISSES the widget re-places instead of offset-jumping', () => {
    // Widget half-extent 10, plane at origin. Arm on the widget (rayThroughZ(0)
    // hits the z=0 plane at x=3, inside the rect), then the second click lands
    // on a distant face at x=50 — well outside the widget rect at its
    // previewed position — so it abandons the offset and re-places, NOT
    // commits a surprise offset.
    const { tool, onPlace, onOffsetCommit, onCancelOffset } = makeTool({
      currentPlane: PLANE,
      widgetCoverage: symmetricCoverage(10),
    })
    tool.onPointerDown(null, rayThroughZ(0)) // arm — hits widget at (3,0,0)
    expect(tool.capturingInput()).toBe(true) // armed
    // Second click straight down onto a distant face at (50,0,0).
    const farFaceRay: Ray = { origin: [50, 0, 3], direction: [0, 0, -1] }
    tool.onPointerDown(
      makeSnap({ x: 50, y: 0, z: 0, elementKind: 'face', object: 9n, element: 9n }),
      farFaceRay,
    )
    expect(onOffsetCommit).not.toHaveBeenCalled()
    expect(onCancelOffset).toHaveBeenCalledTimes(1) // arm abandoned
    expect(onPlace).toHaveBeenCalledTimes(1) // re-placed on the face
    expect(onPlace.mock.calls[0][0]).toEqual([50, 0, 0])
    expect(tool.capturingInput()).toBe(false) // back to idle
  })
})

describe('SectionPlaneTool — delete', () => {
  it('Delete removes the section when idle and one exists', () => {
    const { tool, onDelete } = makeTool({ currentPlane: { origin: [0, 0, 0], normal: [0, 0, 1], active: true } })
    tool.onKey({ key: 'Delete' } as KeyboardEvent)
    expect(onDelete).toHaveBeenCalledTimes(1)
  })

  it('Backspace also removes the section when idle', () => {
    const { tool, onDelete } = makeTool({ currentPlane: { origin: [0, 0, 0], normal: [0, 0, 1], active: true } })
    tool.onKey({ key: 'Backspace' } as KeyboardEvent)
    expect(onDelete).toHaveBeenCalledTimes(1)
  })

  it('Delete is a no-op when no section exists', () => {
    const { tool, onDelete } = makeTool({ currentPlane: null })
    tool.onKey({ key: 'Delete' } as KeyboardEvent)
    expect(onDelete).not.toHaveBeenCalled()
  })

  it('Backspace mid-drag edits the VCB buffer instead of deleting', () => {
    const { tool, onDelete, onMeasurement } = makeTool({
      currentPlane: { origin: [0, 0, 0], normal: [0, 0, 1], active: true },
    })
    tool.onPointerDown(null, rayThroughZ(0))
    tool.onKey({ key: '5' } as KeyboardEvent)
    tool.onKey({ key: 'Backspace' } as KeyboardEvent)
    expect(onDelete).not.toHaveBeenCalled()
    expect(onMeasurement).toHaveBeenCalled()
  })
})

describe('SectionPlaneTool — capturingInput', () => {
  it('is false at idle and true only while offsetting', () => {
    const { tool } = makeTool({ currentPlane: { origin: [0, 0, 0], normal: [0, 0, 1], active: true } })
    expect(tool.capturingInput()).toBe(false)
    tool.onPointerDown(null, rayThroughZ(0))
    expect(tool.capturingInput()).toBe(true)
    tool.cancel()
    expect(tool.capturingInput()).toBe(false)
  })
})

describe('SectionPlaneTool — capturesKey (destructive-Delete guard)', () => {
  // The App-level Delete/Backspace handler backs off exactly when
  // capturesKey(key) is true, so this gating is what keeps Delete from ALSO
  // running a real kernel delete of the document selection while the section
  // tool removes its own section.
  it('captures Delete/Backspace at idle ONLY when a section exists to remove', () => {
    const withSection = makeTool({ currentPlane: { origin: [0, 0, 0], normal: [0, 0, 1], active: true } })
    expect(withSection.tool.capturesKey('Delete')).toBe(true)
    expect(withSection.tool.capturesKey('Backspace')).toBe(true)

    const noSection = makeTool({ currentPlane: null })
    // With nothing of its own to delete, Delete falls through to its normal
    // meaning (delete the document selection) — the tool must NOT capture it.
    expect(noSection.tool.capturesKey('Delete')).toBe(false)
    expect(noSection.tool.capturesKey('Backspace')).toBe(false)
  })

  it('does not capture unrelated keys at idle (tool-switch letters fall through)', () => {
    const { tool } = makeTool({ currentPlane: { origin: [0, 0, 0], normal: [0, 0, 1], active: true } })
    expect(tool.capturesKey('r')).toBe(false)
    expect(tool.capturesKey('m')).toBe(false)
  })

  it('captures the whole keyboard while offsetting (VCB eats letters/space)', () => {
    const { tool } = makeTool({ currentPlane: { origin: [0, 0, 0], normal: [0, 0, 1], active: true } })
    tool.onPointerDown(null, rayThroughZ(0)) // arm offsetting
    expect(tool.capturesKey('5')).toBe(true)
    expect(tool.capturesKey('m')).toBe(true)
    expect(tool.capturesKey(' ')).toBe(true)
    expect(tool.capturesKey('Delete')).toBe(true)
  })
})

describe('SectionPlaneTool — screen-constant preview-quad scaling', () => {
  // The preview quad's screen size at the app's reference fov/viewport (45°,
  // 720px tall) — carried over from the old PREVIEW_SCREEN_K = 0.06 constant
  // so the migration doesn't change how big the hover preview looks at that
  // baseline (same source K as SliceTool's PLANE_SCREEN_PX).
  const REF_FOV_DEG = 45
  const REF_VIEWPORT_H = 720
  const tanHalf = (fovDeg: number) => Math.tan((fovDeg * Math.PI) / 360)
  const expectedScale = (dist: number, fovDeg: number, viewportH: number) => {
    const desiredPixels = (0.06 * REF_VIEWPORT_H) / tanHalf(REF_FOV_DEG)
    return (desiredPixels * dist * tanHalf(fovDeg)) / viewportH
  }
  /** `updateDiskScale` now takes a `worldPerPixel` callback (the CameraRig
   * form, docs/design/camera.md §1) instead of a raw `(camera, viewportH)`
   * pair. */
  const wppPerspective = (fovDeg: number, viewportH: number) => (dist: number) =>
    worldPerPixelPerspective(dist, fovDeg, viewportH)

  function hoverPreview(tool: SectionPlaneTool, preview: THREE.Group) {
    tool.onPointerMove(makeSnap({ kind: 'ground', x: 0, y: 0, z: 0 }), rayThroughZ(0))
    return preview.children[0] as THREE.Group
  }

  it('updateDiskScale matches the old PREVIEW_SCREEN_K * dist size at the reference fov/viewport', () => {
    const { tool, preview } = makeTool()
    const quad = hoverPreview(tool, preview)

    const camera = new THREE.PerspectiveCamera(REF_FOV_DEG)
    camera.position.set(0, 0, 10)
    tool.updateDiskScale(camera, wppPerspective(REF_FOV_DEG, REF_VIEWPORT_H))

    const dist = camera.position.distanceTo(quad.position)
    const expected = expectedScale(dist, REF_FOV_DEG, REF_VIEWPORT_H)
    expect(expected).toBeCloseTo(0.06 * dist, 9) // old K * dist, sanity cross-check
    expect(quad.scale.x).toBeCloseTo(expected, 9)
  })

  it('holds its on-screen size across a FOV change, unlike the old K * dist form', () => {
    const { tool, preview } = makeTool()
    const quad = hoverPreview(tool, preview)

    for (const fov of [20, 45, 70, 100]) {
      const camera = new THREE.PerspectiveCamera(fov)
      camera.position.set(0, 0, 10)
      tool.updateDiskScale(camera, wppPerspective(fov, REF_VIEWPORT_H))
      const dist = camera.position.distanceTo(quad.position)
      expect(quad.scale.x).toBeCloseTo(expectedScale(dist, fov, REF_VIEWPORT_H), 9)
    }
  })

  it('holds its on-screen size across a viewport resize, unlike the old K * dist form', () => {
    const { tool, preview } = makeTool()
    const quad = hoverPreview(tool, preview)
    const camera = new THREE.PerspectiveCamera(REF_FOV_DEG)
    camera.position.set(0, 0, 10)

    for (const viewportH of [400, 720, 1200]) {
      tool.updateDiskScale(camera, wppPerspective(REF_FOV_DEG, viewportH))
      const dist = camera.position.distanceTo(quad.position)
      expect(quad.scale.x).toBeCloseTo(expectedScale(dist, REF_FOV_DEG, viewportH), 9)
    }
  })

  it('is a no-op when no preview is shown', () => {
    const { tool } = makeTool()
    expect(() => tool.updateDiskScale(new THREE.PerspectiveCamera(REF_FOV_DEG), wppPerspective(REF_FOV_DEG, REF_VIEWPORT_H))).not.toThrow()
  })

  it('a degenerate (zero) worldPerPixel collapses the preview to a defined zero size, rather than leaving a stale scale', () => {
    const { tool, preview } = makeTool()
    const quad = hoverPreview(tool, preview)
    const camera = new THREE.PerspectiveCamera(REF_FOV_DEG)
    camera.position.set(0, 0, 10)
    tool.updateDiskScale(camera, wppPerspective(REF_FOV_DEG, 0))
    expect(quad.scale.x).toBe(0)
  })

  it('DESIGN CHANGE: works under an orthographic (parallel-projection) camera too — no longer silently hidden', () => {
    // Before Phase 1, an `instanceof PerspectiveCamera` guard made this a
    // no-op under ortho — the section-plane placement preview would silently
    // vanish the moment the user toggled Parallel Projection.
    const { tool, preview } = makeTool()
    const quad = hoverPreview(tool, preview)
    const ortho = new THREE.OrthographicCamera(-1, 1, 1, -1, 0, 10)
    ortho.position.set(0, 0, 10)
    const wppOrtho = worldPerPixelOrtho(4, 1, REF_VIEWPORT_H)
    tool.updateDiskScale(ortho, () => wppOrtho)
    const expected = ((0.06 * REF_VIEWPORT_H) / tanHalf(REF_FOV_DEG)) * wppOrtho / 2
    expect(quad.scale.x).toBeCloseTo(expected, 9)
    expect(quad.scale.x).toBeGreaterThan(0)
  })
})

// P5 (D3-04): after a section offset commits, retyping a distance corrects it
// until the next click; digits never fall through to the tool shortcuts (1-6).
describe('SectionPlaneTool — retype after the offset commits (P5 / D3-04)', () => {
  const PLANE: SectionPlane = { origin: [0, 0, 0], normal: [0, 0, 1], active: true }
  const key = (k: string) => ({ key: k, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

  function commitTyped() {
    const made = makeTool({ currentPlane: PLANE })
    made.tool.onPointerDown(null, rayThroughZ(0))
    for (const k of '1') made.tool.onKey(key(k))
    made.tool.onKey(key('Enter'))
    expect(made.onOffsetCommit).toHaveBeenCalledTimes(1)
    return made
  }

  it.each(['1', '2', '6'])('captures %s right after the offset is committed', (k) => {
    const { tool } = commitTyped()
    expect(tool.capturesKey(k)).toBe(true)
  })

  it('typing 3 then Enter re-applies a 3 m offset from the original plane', () => {
    const { tool, onOffsetCommit } = commitTyped()
    tool.onKey(key('3'))
    tool.onKey(key('Enter'))
    expect(onOffsetCommit.mock.calls.length).toBeGreaterThan(1)
    const last = onOffsetCommit.mock.calls[onOffsetCommit.mock.calls.length - 1][0] as SectionPlane
    expect(last.origin[2]).toBeCloseTo(3, 9)
  })
})

// Track T tests (D2, D7, D25): written first, they fail on the base.
describe('SectionPlaneTool — retype window keeps Delete/Backspace and clears on resets (track T / D2 D7 D25)', () => {
  const PLANE: SectionPlane = { origin: [0, 0, 0], normal: [0, 0, 1], active: true }
  const key = (k: string) => ({ key: k, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

  function commitTyped() {
    const made = makeTool({ currentPlane: PLANE })
    made.tool.onPointerDown(null, rayThroughZ(0))
    made.tool.onKey(key('1'))
    made.tool.onKey(key('Enter'))
    expect(made.onOffsetCommit).toHaveBeenCalledTimes(1)
    return made
  }

  /** Mirror Viewport's disarmActivePostCommitWindow + document reset: call each
   *  hook only where the tool defines it. */
  function runHooks(tool: unknown, names: string[]) {
    for (const n of names) {
      const fn = (tool as Record<string, unknown>)[n]
      if (typeof fn === 'function') (fn as () => void).call(tool)
    }
  }

  it('D2: Delete after a typed commit with an empty buffer removes the section', () => {
    const { tool, onDelete } = commitTyped()
    tool.onKey(key('Delete'))
    expect(onDelete).toHaveBeenCalledTimes(1)
  })

  it('D2: Backspace after a typed commit with an empty buffer removes the section', () => {
    const { tool, onDelete } = commitTyped()
    tool.onKey(key('Backspace'))
    expect(onDelete).toHaveBeenCalledTimes(1)
  })

  it('D2: Backspace with a non-empty buffer edits the buffer and does not delete', () => {
    const { tool, onDelete, onMeasurement } = commitTyped()
    tool.onKey(key('5'))
    expect(tool.capturesKey('Backspace')).toBe(true)
    onMeasurement.mockClear()
    tool.onKey(key('Backspace'))
    expect(onDelete).not.toHaveBeenCalled()
    expect(onMeasurement).toHaveBeenCalled() // buffer readout was refreshed (now empty)
    // Buffer is empty again: the next Backspace deletes the section.
    tool.onKey(key('Backspace'))
    expect(onDelete).toHaveBeenCalledTimes(1)
  })

  it.each([
    ['undo/redo/delete (forgetRecall / disarmRetype)', ['forgetRecall', 'disarmRetype']],
    ['document reset (onDocumentReset)', ['onDocumentReset']],
  ])('D7: retype after %s does nothing', (_label, hooks) => {
    const { tool, onOffsetCommit } = commitTyped()
    runHooks(tool, hooks)
    onOffsetCommit.mockClear()
    tool.onKey(key('3'))
    tool.onKey(key('Enter'))
    expect(onOffsetCommit).not.toHaveBeenCalled()
  })

  it('D25: a leading minus is captured and a negative distance is retyped', () => {
    const { tool, onOffsetCommit } = commitTyped()
    expect(tool.capturesKey('-')).toBe(true)
    tool.onKey(key('-'))
    tool.onKey(key('3'))
    tool.onKey(key('Enter'))
    expect(onOffsetCommit.mock.calls.length).toBeGreaterThan(1)
    const last = onOffsetCommit.mock.calls[onOffsetCommit.mock.calls.length - 1][0] as SectionPlane
    expect(last.origin[2]).toBeCloseTo(-3, 9)
  })
})

// Track T round 2 (R1, R3, R4): written first, they fail on the base.
describe('SectionPlaneTool — retype window, round 2 (R1 R3 R4)', () => {
  const PLANE: SectionPlane = { origin: [0, 0, 0], normal: [0, 0, 1], active: true }
  const key = (k: string) => ({ key: k, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent

  function commitTyped() {
    const made = makeTool({ currentPlane: PLANE })
    made.tool.onPointerDown(null, rayThroughZ(0))
    made.tool.onKey(key('1'))
    made.tool.onKey(key('Enter'))
    expect(made.onOffsetCommit).toHaveBeenCalledTimes(1)
    return made
  }

  it('R1: after Delete through the tool key path, a digit and Enter do not recreate the section', () => {
    const { tool, onDelete, onOffsetCommit, setCurrentPlane } = commitTyped()
    tool.onKey(key('Delete'))
    expect(onDelete).toHaveBeenCalledTimes(1)
    setCurrentPlane(null) // the Viewport's onDelete removed the section
    onOffsetCommit.mockClear()
    tool.onKey(key('7'))
    tool.onKey(key('Enter'))
    expect(onOffsetCommit).not.toHaveBeenCalled()
    expect(tool.capturesKey('7')).toBe(false)
  })

  it('R1: Backspace on an empty buffer also ends the retype window', () => {
    const { tool, onOffsetCommit, setCurrentPlane } = commitTyped()
    tool.onKey(key('Backspace'))
    setCurrentPlane(null)
    onOffsetCommit.mockClear()
    tool.onKey(key('7'))
    tool.onKey(key('Enter'))
    expect(onOffsetCommit).not.toHaveBeenCalled()
  })

  it('R1: Delete with a half-typed buffer clears the buffer and the window', () => {
    const { tool, onOffsetCommit, setCurrentPlane } = commitTyped()
    tool.onKey(key('5'))
    tool.onKey(key('Delete'))
    setCurrentPlane(null)
    onOffsetCommit.mockClear()
    tool.onKey(key('Enter'))
    tool.onKey(key('7'))
    tool.onKey(key('Enter'))
    expect(onOffsetCommit).not.toHaveBeenCalled()
  })

  it('R3: Escape needs the tool while a retype buffer is open (hasArmedGesture), and clears it', () => {
    const { tool, onOffsetCommit } = commitTyped()
    const t = tool as unknown as { hasArmedGesture?: () => boolean }
    expect(t.hasArmedGesture?.() ?? false).toBe(false) // empty buffer: Escape may pop the context
    tool.onKey(key('5'))
    expect(t.hasArmedGesture?.() ?? false).toBe(true)
    tool.onKey(key('Escape'))
    expect(t.hasArmedGesture?.() ?? false).toBe(false)
    onOffsetCommit.mockClear()
    tool.onKey(key('Enter'))
    expect(onOffsetCommit).not.toHaveBeenCalled()
  })

  it('R4: after the section is replaced by null (Scene activation), a retype does nothing', () => {
    const { tool, onOffsetCommit, setCurrentPlane } = commitTyped()
    setCurrentPlane(null)
    onOffsetCommit.mockClear()
    tool.onKey(key('3'))
    tool.onKey(key('Enter'))
    expect(onOffsetCommit).not.toHaveBeenCalled()
  })

  it('R4: after the Section Cut is toggled off, a retype does not apply the stale base', () => {
    const { tool, onOffsetCommit, setCurrentPlane } = commitTyped()
    setCurrentPlane({ ...PLANE, active: false })
    onOffsetCommit.mockClear()
    tool.onKey(key('3'))
    tool.onKey(key('Enter'))
    expect(onOffsetCommit).not.toHaveBeenCalled()
  })
})

describe('SectionPlaneTool — sweep hint seen straight on', () => {
  const plane: SectionPlane = { origin: [0, 0, 0], normal: [0, 0, 1], active: true }

  it('says to type a distance when the view looks along the normal', () => {
    const { tool } = makeTool({ currentPlane: plane })
    tool.onPointerDown(null, GROUND_RAY)
    expect(tool.statusHint()).toContain('Type a distance')
  })

  it('keeps the move-to-sweep hint from an angled view', () => {
    const { tool } = makeTool({ currentPlane: plane })
    tool.onPointerDown(null, { origin: [0, -5, 5], direction: [0, Math.SQRT1_2, -Math.SQRT1_2] })
    expect(tool.statusHint()).toContain('Move to sweep')
  })
})

describe('SectionPlaneTool — the pointer cannot move a sweep seen straight on', () => {
  const plane: SectionPlane = { origin: [0, 0, 0], normal: [0, 0, 1], active: true }

  /** A Top view ray over (x, 0), tilted off the normal by less than the
   * end-on tolerance, as a camera matrix leaves it: the axis projection
   * along it is far from zero. */
  const topRay = (x: number): Ray => {
    const len = Math.hypot(0.001, 1)
    return { origin: [x, 0, 5], direction: [0.001 / len, 0, -1 / len] }
  }

  const key = (k: string) => ({ key: k, preventDefault: () => { /* no-op */ } }) as unknown as KeyboardEvent
  const offsets = (fn: ReturnType<typeof vi.fn>) => fn.mock.calls.map((c) => (c[0] as SectionPlane).origin[2])

  it('a move leaves the cut where it was', () => {
    const { tool, onOffsetPreview } = makeTool({ currentPlane: plane })
    tool.onPointerDown(null, topRay(1))
    tool.onPointerMove(null, topRay(1.2))
    tool.onPointerMove(null, topRay(-2))
    for (const z of offsets(onOffsetPreview)) expect(z).toBeCloseTo(0, 9)
  })

  it('a second click commits no pointer-derived offset', () => {
    const { tool, onOffsetCommit, onToggle } = makeTool({ currentPlane: plane })
    tool.onPointerDown(null, topRay(1))
    tool.onPointerMove(null, topRay(2))
    tool.onPointerDown(null, topRay(2))
    expect(onOffsetCommit).not.toHaveBeenCalled()
    expect(onToggle).toHaveBeenCalledTimes(1)
  })

  it('a second click commits the typed distance', () => {
    const { tool, onOffsetCommit, onToggle } = makeTool({ currentPlane: plane })
    tool.onPointerDown(null, topRay(1))
    for (const k of ['-', '0', '.', '4']) tool.onKey(key(k))
    tool.onPointerDown(null, topRay(2))
    expect(onToggle).not.toHaveBeenCalled()
    expect(onOffsetCommit).toHaveBeenCalledTimes(1)
    expect((onOffsetCommit.mock.calls[0][0] as SectionPlane).origin[2]).toBeCloseTo(-0.4, 9)
  })

  it('a second click with an unreadable distance turns the entry red and keeps the sweep', () => {
    const { tool, onOffsetCommit, onToggle, onToast, onMeasurement } = makeTool({ currentPlane: plane })
    tool.onPointerDown(null, topRay(1))
    for (const k of ['2', ',', '5', ',', '3']) tool.onKey(key(k))
    tool.onPointerDown(null, topRay(2))
    expect(onOffsetCommit).not.toHaveBeenCalled()
    expect(onToggle).not.toHaveBeenCalled()
    expect(onToast).not.toHaveBeenCalled()
    expect(onMeasurement.mock.calls.at(-1)?.[1]?.blocked).toEqual({ code: 'TypedValueUnused', reason: "Can't read “2,5,3”." })
    expect(tool.capturingInput()).toBe(true)
  })

  it.each(['-', '.', ','])('a second click with only "%s" typed is refused as Enter refuses it', (entry) => {
    const outcome = (end: (tool: ReturnType<typeof makeTool>['tool']) => void) => {
      const t = makeTool({ currentPlane: plane })
      t.tool.onPointerDown(null, topRay(1))
      t.tool.onKey(key(entry))
      end(t.tool)
      return [t.onOffsetCommit.mock.calls, t.onToggle.mock.calls, t.onToast.mock.calls, t.tool.capturingInput()]
    }
    const entered = outcome((tool) => tool.onKey(key('Enter')))
    expect(outcome((tool) => tool.onPointerDown(null, topRay(2)))).toEqual(entered)
    expect(entered[1]).toEqual([])
    expect(entered[3]).toBe(true)
  })

  it('orbiting out of an end-on grab does not jump the cut', () => {
    const { tool, onOffsetPreview } = makeTool({ currentPlane: plane })
    tool.onPointerDown(null, topRay(1))
    tool.onPointerMove(null, topRay(1))
    tool.onViewChanged()
    tool.onPointerMove(null, rayThroughZ(2))
    expect(offsets(onOffsetPreview).at(-1)).toBeCloseTo(0, 9)
    tool.onPointerMove(null, rayThroughZ(2.5))
    expect(offsets(onOffsetPreview).at(-1)).toBeCloseTo(0.5, 9)
  })

  it('orbiting into end-on and out again keeps the swept offset', () => {
    const { tool, onOffsetPreview, onOffsetCommit } = makeTool({ currentPlane: plane })
    tool.onPointerDown(null, rayThroughZ(0))
    tool.onPointerMove(null, rayThroughZ(1))
    tool.onViewChanged()
    tool.onPointerMove(null, topRay(1))
    expect(offsets(onOffsetPreview).at(-1)).toBeCloseTo(1, 9)
    tool.onViewChanged()
    // Orbited out, and clicked before the pointer moved again.
    tool.onPointerDown(null, rayThroughZ(3))
    expect((onOffsetCommit.mock.calls[0][0] as SectionPlane).origin[2]).toBeCloseTo(1, 9)
  })

  it('in one view, a pointer passing through the end-on spot keeps following it', () => {
    const { tool, onOffsetPreview } = makeTool({ currentPlane: plane })
    tool.onPointerDown(null, rayThroughZ(0))
    tool.onPointerMove(null, rayThroughZ(1))
    tool.onPointerMove(null, topRay(1))
    tool.onPointerMove(null, rayThroughZ(2))
    expect(offsets(onOffsetPreview).at(-1)).toBeCloseTo(2, 9)
  })
})
