import { describe, it, expect, vi } from 'vitest'
import * as THREE from 'three'
import { SliceTool } from './SliceTool'
import type { Snap } from './types'
import type { Scene as WasmScene } from '../wasm/loader'
import type { Ray } from '../viewport/math'
import { worldPerPixelPerspective, worldPerPixelOrtho } from '../viewport/math'

const RAY: Ray = { origin: [0, 0, 5], direction: [0, 0, -1] }

function makeSnap(overrides: Partial<Snap> = {}): Snap {
  return { x: 0, y: 0, z: 0, kind: 'ground', ...overrides }
}

/** Minimal WasmScene stub — only the members SliceTool calls. No face under
 * the ray and no object under the cursor, so the plane follows the locked
 * (default Z) axis and no commit is attempted. */
function makeWasmScene(): WasmScene {
  return {
    face_plane: vi.fn(() => {
      throw new Error('not a live world-object face')
    }),
    pick_face: vi.fn(() => undefined),
  } as unknown as WasmScene
}

function makeTool() {
  const preview = new THREE.Group()
  const onSliceCommitted = vi.fn()
  const onToast = vi.fn()
  const onMeasurement = vi.fn()
  const wasmScene = makeWasmScene()
  const tool = new SliceTool(wasmScene, preview, onSliceCommitted, onToast, onMeasurement)
  return { tool, preview, onSliceCommitted, onToast, onMeasurement, wasmScene }
}

describe('SliceTool — screen-constant preview-plane scaling', () => {
  // The preview plane's screen size at the app's reference fov/viewport (45°,
  // 720px tall) — carried over from the old PLANE_SCREEN_K = 0.06 constant so
  // the migration doesn't change how big the cut-plane preview looks at that
  // baseline.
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

  function hoverPreview(tool: SliceTool, preview: THREE.Group) {
    tool.onPointerMove(makeSnap({ kind: 'ground', x: 0, y: 0, z: 0 }), RAY)
    return preview.children[0] as THREE.Group
  }

  it('shows a preview plane on hover, centered at the snap point', () => {
    const { tool, preview } = makeTool()
    const quad = hoverPreview(tool, preview)
    expect(quad.position.toArray()).toEqual([0, 0, 0])
  })

  it('updateDiskScale matches the old PLANE_SCREEN_K * dist size at the reference fov/viewport', () => {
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
    // no-op under ortho — the cut-plane preview would silently vanish the
    // moment the user toggled Parallel Projection.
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

function makeFacePick(object: bigint, face: bigint, instance?: bigint) {
  return {
    object: () => object,
    face: () => face,
    depth: () => 1,
    instance: () => instance,
    free: vi.fn(),
  }
}

describe('SliceTool — commit routing', () => {
  it('a plain world object slices via slice_object', () => {
    const preview = new THREE.Group()
    const onSliceCommitted = vi.fn()
    const onToast = vi.fn()
    const wasmScene = {
      face_plane: vi.fn(() => { throw new Error('not a face') }),
      pick_face: vi.fn(() => makeFacePick(3n, 4n)),
      slice_object: vi.fn(() => new BigUint64Array([10n, 11n])),
    } as unknown as WasmScene
    const tool = new SliceTool(wasmScene, preview, onSliceCommitted, onToast)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)

    expect(wasmScene.slice_object).toHaveBeenCalledTimes(1)
    expect((wasmScene.slice_object as ReturnType<typeof vi.fn>).mock.calls[0][0]).toBe(3n)
    expect(onSliceCommitted).toHaveBeenCalledWith(10n)
  })

  it('a component that is not a linked copy slices through its definition too', () => {
    const preview = new THREE.Group()
    const onSliceCommitted = vi.fn()
    const onToast = vi.fn()
    const wasmScene = {
      face_plane: vi.fn(() => { throw new Error('not a face') }),
      pick_face: vi.fn(() => makeFacePick(3n, 4n, 99n)),
      slice_object: vi.fn(),
      slice_def_member: vi.fn(() => new BigUint64Array([55n, 56n])),
      is_linked: vi.fn(() => false),
      session_stack: vi.fn(() => []),
    } as unknown as WasmScene
    const tool = new SliceTool(wasmScene, preview, onSliceCommitted, onToast)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)

    expect(wasmScene.slice_object).not.toHaveBeenCalled()
    expect(wasmScene.slice_def_member).toHaveBeenCalledTimes(1)
    expect(onToast).not.toHaveBeenCalled()
    expect(onSliceCommitted).toHaveBeenCalledWith(55n, 99n)
  })

  it('slicing_a_placement_slices_the_definition (a linked copy, no context to enter)', () => {
    const preview = new THREE.Group()
    const onSliceCommitted = vi.fn()
    const onToast = vi.fn()
    const wasmScene = {
      face_plane: vi.fn(() => { throw new Error('not a face') }),
      pick_face: vi.fn(() => makeFacePick(3n, 4n, 99n)),
      slice_object: vi.fn(),
      slice_def_member: vi.fn(() => new BigUint64Array([55n, 56n])),
      is_linked: vi.fn(() => true),
      session_stack: vi.fn(() => []),
    } as unknown as WasmScene
    const tool = new SliceTool(wasmScene, preview, onSliceCommitted, onToast)

    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)

    expect(wasmScene.slice_object).not.toHaveBeenCalled()
    expect(wasmScene.slice_def_member).toHaveBeenCalledTimes(1)
    expect((wasmScene.slice_def_member as ReturnType<typeof vi.fn>).mock.calls[0].slice(0, 2)).toEqual([99n, 3n])
    // The copy that was picked is what gets selected, not the shared part.
    expect(onSliceCommitted).toHaveBeenCalledWith(55n, 99n)
  })

  it('a placement whose own part is locked is blocked before the click', () => {
    const wasmScene = {
      face_plane: vi.fn(() => { throw new Error('not a face') }),
      pick_face: vi.fn(() => makeFacePick(3n, 4n, 99n)),
      slice_def_member: vi.fn(),
      // The placement is free; the part inside its shape is locked.
      node_frozen: vi.fn((kind: number, id: bigint) => (kind === 0 && id === 3n ? { kind: 'object', id } : undefined)),
      session_stack: vi.fn(() => []),
    } as unknown as WasmScene
    const onToast = vi.fn()
    const tool = new SliceTool(wasmScene, new THREE.Group(), vi.fn(), onToast)
    tool.onPointerMove(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
    expect(tool.hoverHint()).toBe('Locked')
    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
    expect(wasmScene.slice_def_member).not.toHaveBeenCalled()
    expect(onToast.mock.calls.map((c) => c[0])).toEqual(['Locked'])
  })

  it('a linked copy is out of scope while a group or component is open for editing', () => {
    const wasmScene = {
      face_plane: vi.fn(() => { throw new Error('not a face') }),
      pick_face: vi.fn(() => makeFacePick(3n, 4n, 99n)),
      slice_object: vi.fn(),
      slice_def_member: vi.fn(),
      is_linked: vi.fn(() => true),
      session_stack: vi.fn(() => [1n]),
    } as unknown as WasmScene
    const onToast = vi.fn()
    const tool = new SliceTool(wasmScene, new THREE.Group(), vi.fn(), onToast)
    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
    expect(wasmScene.slice_def_member).not.toHaveBeenCalled()
    expect(onToast).toHaveBeenCalledTimes(1)
  })

  // component-edit-parity.md phase A2.
  describe('inside a component instance context', () => {
    const INSTANCE = 42n
    const COMPONENT = 5n

    it('a member face slices via slice_def_member, never the world slice_object', () => {
      const preview = new THREE.Group()
      const onSliceCommitted = vi.fn()
      const onToast = vi.fn()
      const wasmScene = {
        face_plane: vi.fn(() => { throw new Error('not a face') }),
        pick_face: vi.fn(() => makeFacePick(3n, 4n, INSTANCE)),
        slice_object: vi.fn(),
        slice_def_member: vi.fn(() => new BigUint64Array([10n, 11n])),
      } as unknown as WasmScene
      const tool = new SliceTool(wasmScene, preview, onSliceCommitted, onToast)
      tool.setEditContext({ kind: 'instance', id: INSTANCE, component: COMPONENT })

      tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)

      expect(wasmScene.slice_def_member).toHaveBeenCalledTimes(1)
      const call = (wasmScene.slice_def_member as ReturnType<typeof vi.fn>).mock.calls[0]
      expect(call[0]).toBe(INSTANCE)
      expect(call[1]).toBe(3n)
      expect(wasmScene.slice_object).not.toHaveBeenCalled()
      expect(onSliceCommitted).toHaveBeenCalledWith(10n)
    })

    it('a face outside the entered instance is out of scope', () => {
      const preview = new THREE.Group()
      const onSliceCommitted = vi.fn()
      const onToast = vi.fn()
      const wasmScene = {
        face_plane: vi.fn(() => { throw new Error('not a face') }),
        pick_face: vi.fn(() => makeFacePick(3n, 4n, 99n)), // a different instance
        slice_object: vi.fn(),
        slice_def_member: vi.fn(),
      } as unknown as WasmScene
      const tool = new SliceTool(wasmScene, preview, onSliceCommitted, onToast)
      tool.setEditContext({ kind: 'instance', id: INSTANCE, component: COMPONENT })

      tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)

      expect(wasmScene.slice_object).not.toHaveBeenCalled()
      expect(wasmScene.slice_def_member).not.toHaveBeenCalled()
      expect(onSliceCommitted).not.toHaveBeenCalled()
    })

    it('a plain WORLD object is out of scope while editing an instance', () => {
      const preview = new THREE.Group()
      const onSliceCommitted = vi.fn()
      const onToast = vi.fn()
      const wasmScene = {
        face_plane: vi.fn(() => { throw new Error('not a face') }),
        pick_face: vi.fn(() => makeFacePick(3n, 4n, undefined)), // plain world object
        slice_object: vi.fn(),
        slice_def_member: vi.fn(),
      } as unknown as WasmScene
      const tool = new SliceTool(wasmScene, preview, onSliceCommitted, onToast)
      tool.setEditContext({ kind: 'instance', id: INSTANCE, component: COMPONENT })

      tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)

      expect(wasmScene.slice_object).not.toHaveBeenCalled()
      expect(wasmScene.slice_def_member).not.toHaveBeenCalled()
    })
  })
})

function makeKeyEvent(key: string): KeyboardEvent {
  return { key, preventDefault: () => { /* no-op */ } } as unknown as KeyboardEvent
}

describe('SliceTool — hasArmedGesture (distinct from the unconditional capturingInput, component-edit-parity.md phase A2)', () => {
  function makeTool() {
    const preview = new THREE.Group()
    const onSliceCommitted = vi.fn()
    const onToast = vi.fn()
    const wasmScene = {
      face_plane: vi.fn(() => { throw new Error('not a face') }),
      pick_face: vi.fn(() => undefined),
      slice_object: vi.fn(),
    } as unknown as WasmScene
    const tool = new SliceTool(wasmScene, preview, onSliceCommitted, onToast)
    return { tool }
  }

  it('capturingInput() is false with nothing typed, so Space and the tool letters reach the shortcut table', () => {
    const { tool } = makeTool()
    expect(tool.capturingInput()).toBe(false)
    expect(tool.hasArmedGesture()).toBe(false)
    for (const key of [' ', 'r', 'm', 'l', 'p', 'Enter', 'Backspace', '/', "'"]) {
      expect(tool.capturesKey(key)).toBe(false)
    }
  })

  it('only a digit, a dot or a minus opens the typed offset; then the full length grammar and Enter belong to Slice', () => {
    const { tool } = makeTool()
    for (const key of ['0', '5', '9', '.', '-']) expect(tool.capturesKey(key)).toBe(true)
    tool.onKey(makeKeyEvent('1'))
    expect(tool.capturingInput()).toBe(true)
    expect(tool.hasArmedGesture()).toBe(true)
    for (const key of ['2', 'c', 'm', "'", '"', '/', ' ', 'Backspace', 'Enter']) {
      expect(tool.capturesKey(key)).toBe(true)
    }
  })

  it('Escape clears the typed buffer first, then the lock, then the tool', () => {
    const { tool } = makeTool()
    tool.onPointerMove(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
    tool.onKey(makeKeyEvent('Shift')) // lock
    tool.onKey(makeKeyEvent('2'))
    tool.onKey(makeKeyEvent('Escape'))
    expect(tool.capturingInput()).toBe(false)
    expect(tool.hasArmedGesture()).toBe(true) // lock still held
    tool.onKey(makeKeyEvent('Escape'))
    expect(tool.hasArmedGesture()).toBe(false)
  })

  it('hasArmedGesture() becomes true only once a plane lock is engaged (Shift), and false again once lifted', () => {
    const { tool } = makeTool()
    tool.onPointerMove(makeSnap({ x: 0, y: 0, z: 0 }), RAY) // establish a hover normal
    tool.onKey(makeKeyEvent('Shift')) // engage the lock
    expect(tool.hasArmedGesture()).toBe(true)

    tool.onKey(makeKeyEvent('Escape')) // first Escape lifts the lock, per the tool's own semantics
    expect(tool.hasArmedGesture()).toBe(false)
  })
})

describe('SliceTool — setEditContext aborts an armed gesture on a genuine change (component-edit-parity.md phase A2)', () => {
  function makeTool() {
    const preview = new THREE.Group()
    const onSliceCommitted = vi.fn()
    const onToast = vi.fn()
    const wasmScene = {
      face_plane: vi.fn(() => { throw new Error('not a face') }),
      pick_face: vi.fn(() => undefined),
      slice_object: vi.fn(),
    } as unknown as WasmScene
    const tool = new SliceTool(wasmScene, preview, onSliceCommitted, onToast)
    return { tool }
  }

  it('a genuine context change drops an engaged plane lock instead of silently carrying a stale-frame normal into the new context', () => {
    const { tool } = makeTool()
    tool.setEditContext({ kind: 'instance', id: 9n, component: 90n })
    tool.onPointerMove(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
    tool.onKey(makeKeyEvent('Shift'))
    expect(tool.hasArmedGesture()).toBe(true)

    tool.setEditContext({ kind: 'top' })

    expect(tool.hasArmedGesture()).toBe(false)
  })

  it('re-pushing the SAME context is a no-op — an engaged lock survives it untouched', () => {
    const { tool } = makeTool()
    const ctx = { kind: 'instance' as const, id: 9n, component: 90n }
    tool.setEditContext(ctx)
    tool.onPointerMove(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
    tool.onKey(makeKeyEvent('Shift'))
    expect(tool.hasArmedGesture()).toBe(true)

    tool.setEditContext({ kind: 'instance', id: 9n, component: 90n })

    expect(tool.hasArmedGesture()).toBe(true)
  })
})

describe('SliceTool — a click with an unreadable offset typed', () => {
  it('slices nothing and shows the entry red', () => {
    const preview = new THREE.Group()
    const onSliceCommitted = vi.fn()
    const onToast = vi.fn()
    const onMeasurement = vi.fn()
    const wasmScene = {
      face_plane: vi.fn(() => { throw new Error('not a face') }),
      pick_face: vi.fn(() => makeFacePick(3n, 4n)),
      slice_object: vi.fn(() => new BigUint64Array([10n, 11n])),
    } as unknown as WasmScene
    const tool = new SliceTool(wasmScene, preview, onSliceCommitted, onToast, onMeasurement)
    for (const ch of '1,000.5') tool.onKey(makeKeyEvent(ch))
    tool.onPointerDown(makeSnap({ x: 0, y: 0, z: 0 }), RAY)
    expect(wasmScene.slice_object).not.toHaveBeenCalled()
    expect(onSliceCommitted).not.toHaveBeenCalled()
    expect(onToast).not.toHaveBeenCalled()
    expect(onMeasurement.mock.calls.at(-1)?.[1]?.blocked?.code).toBe('TypedValueUnused')
  })
})
