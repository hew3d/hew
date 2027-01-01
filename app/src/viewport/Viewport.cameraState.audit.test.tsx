/**
 * Camera-mode state the viewport holds (orbit controls on/off, the camera-nav
 * drag binding, latched Fly) must not outlive the tool that set it.
 *
 * Mounts the REAL `Viewport` over the REAL compiled kernel; only three's
 * `WebGLRenderer` is replaced.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import Viewport, { type ViewportApi } from './Viewport'

const orbit: { current: { enabled: boolean; maxDistance: number; object: { position: { x: number; y: number; z: number; set(x: number, y: number, z: number): unknown } } } | null } = vi.hoisted(() => ({ current: null }))
vi.mock('three/examples/jsm/controls/OrbitControls.js', async (importOriginal) => {
  const actual = await importOriginal<typeof import('three/examples/jsm/controls/OrbitControls.js')>()
  class Recorded extends actual.OrbitControls {
    constructor(...args: ConstructorParameters<typeof actual.OrbitControls>) {
      super(...args)
      orbit.current = this
    }
  }
  return { ...actual, OrbitControls: Recorded }
})

const engine = vi.hoisted(() => ({ webKitGtk: false }))
vi.mock('../platform', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../platform')>()),
  get isWebKitGtk() {
    return engine.webKitGtk
  },
}))

vi.mock('three', async (importOriginal) => {
  const actual = await importOriginal<typeof import('three')>()
  /** Everything the Viewport asks of a renderer is accepted and does nothing. */
  function FakeRenderer(): unknown {
    const real: Record<string | symbol, unknown> = {
      domElement: document.createElement('canvas'),
      info: { render: { calls: 0, triangles: 0, frame: 0 }, memory: { geometries: 0, textures: 0 }, reset() {} },
      capabilities: { maxTextureSize: 4096, isWebGL2: true, getMaxAnisotropy: () => 1 },
      shadowMap: {},
      getPixelRatio: () => 1,
      getSize: (v: { set(x: number, y: number): unknown }) => v.set(800, 600),
      getDrawingBufferSize: (v: { set(x: number, y: number): unknown }) => v.set(800, 600),
      getContext: () => null,
      getRenderTarget: () => null,
      getClearColor: (c: unknown) => c,
      getClearAlpha: () => 1,
    }
    return new Proxy(real, {
      get(target, prop) {
        if (prop in target) return target[prop]
        const noop = () => {}
        target[prop] = noop
        return noop
      },
    })
  }
  return { ...actual, WebGLRenderer: FakeRenderer }
})

import * as THREE from 'three'
import { LibraryPlaceTool } from '../tools/LibraryPlaceTool'
import { FlyIntegrator } from './flyNavigation'

const here = dirname(fileURLToPath(import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })

  vi.stubGlobal('ResizeObserver', class {
    observe() {}
    unobserve() {}
    disconnect() {}
  })
  // jsdom lays nothing out: give the viewport a size.
  for (const [prop, value] of [['clientWidth', 800], ['clientHeight', 600]] as const) {
    Object.defineProperty(HTMLElement.prototype, prop, { configurable: true, get: () => value })
  }
  HTMLElement.prototype.getBoundingClientRect = () =>
    ({ left: 0, top: 0, right: 800, bottom: 600, width: 800, height: 600, x: 0, y: 0, toJSON: () => ({}) }) as DOMRect
  HTMLElement.prototype.setPointerCapture = () => {}
  HTMLElement.prototype.releasePointerCapture = () => {}
  HTMLElement.prototype.hasPointerCapture = () => false
  HTMLCanvasElement.prototype.getContext = (() => null) as typeof HTMLCanvasElement.prototype.getContext
  document.elementFromPoint = () => null
})

beforeEach(() => {
})
afterEach(() => {
  engine.webKitGtk = false
  vi.restoreAllMocks()
})

// ------------------------------------------------------------------ harness

let seq = 0

function mount(tool: string) {
  const scene = new Scene()
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  const reverted = vi.fn()
  const props = {
    wasmScene: scene as unknown as WasmScene,
    apiRef,
    onToolReverted: reverted,
    onToast: vi.fn(),
  }
  const view = render(<Viewport {...props} activeTool="Select" activeToolSeq={++seq} />)
  const choose = (name: string) => view.rerender(<Viewport {...props} activeTool={name} activeToolSeq={++seq} />)
  if (tool !== 'Select') choose(tool)
  const canvas = view.container.querySelector('canvas')
  if (canvas === null || apiRef.current === null) throw new Error('the viewport did not mount')
  return { canvas, api: () => apiRef.current!, choose, reverted }
}

const library = (): Parameters<ViewportApi['armLibraryPlacement']>[0] => ({
  bytes: new Uint8Array([1]),
  sourceId: null,
  contentHash: null,
  displayName: 'Chair',
  ghost: new THREE.Group(),
  bboxMin: [0, 0, 0],
  bboxMax: [1, 1, 1],
})

function escape(): void {
  act(() => {
    fireEvent.keyDown(document.body, { key: 'Escape' })
  })
}

describe('a placement armed while a walkthrough tool is active', () => {
  for (const tool of ['Walk', 'Look Around', 'Position Camera']) {
    it(`from ${tool}: orbit and wheel work once it ends`, () => {
      const m = mount(tool)
      expect(orbit.current!.enabled).toBe(false)
      act(() => m.api().armLibraryPlacement(library()))
      escape()
      expect(orbit.current!.enabled).toBe(true)
    })
  }
})

describe('a placement armed while a camera tool is active', () => {
  for (const tool of ['Orbit', 'Pan', 'Zoom', 'Zoom Window']) {
    it(`from ${tool}: the ghost follows the pointer`, () => {
      const move = vi.spyOn(LibraryPlaceTool.prototype, 'onPointerMove')
      const m = mount(tool)
      act(() => m.api().armLibraryPlacement(library()))
      act(() => {
        fireEvent.pointerMove(m.canvas, { clientX: 300, clientY: 400, pointerId: 1, pointerType: 'mouse' })
      })
      expect(move).toHaveBeenCalled()
    })
  }
})

describe('choosing a camera tool during a latched flight from a walkthrough tool', () => {
  for (const tool of ['Orbit', 'Pan', 'Zoom', 'Zoom Window']) {
    it(`${tool}: the camera controls work`, () => {
      const m = mount('Walk')
      act(() => m.api().setFlyLatched(true))
      m.choose(tool)
      expect(m.api().getFlyState().mode).not.toBe('latched')
      expect(orbit.current!.enabled).toBe(true)
    })
  }
})

describe('an armed placement and the tool that is already highlighted', () => {
  it('is reported as armed, and applying the same tool again ends it', () => {
    const m = mount('Line')
    expect(m.api().placementArmed()).toBe(false)
    const done = vi.fn()
    act(() => m.api().armLibraryPlacement(library(), done))
    expect(m.api().placementArmed()).toBe(true)
    m.choose('Line')
    expect(done).toHaveBeenCalledWith(false)
    expect(m.api().placementArmed()).toBe(false)
  })
})

describe('leaving a walkthrough tool far from the pivot', () => {
  it('leaves the eye where it is', () => {
    const m = mount('Walk')
    act(() => {
      orbit.current!.object.position.set(400, 0, 1.6)
    })
    m.choose('Select')
    const [x, y, z] = m.api().getCameraState().eye
    expect(x).toBeCloseTo(400, 3)
    expect(y).toBeCloseTo(0, 3)
    expect(z).toBeCloseTo(1.6, 3)
  })
})

describe('a latched flight and the Command key', () => {
  it('lets go of the movement keys when Command is released', () => {
    const press = vi.spyOn(FlyIntegrator.prototype, 'press')
    const m = mount('Select')
    act(() => m.api().setFlyLatched(true))
    act(() => {
      fireEvent.keyDown(document.body, { key: 'w', code: 'KeyW' })
    })
    const flight = press.mock.contexts[0] as unknown as { held: Set<string> }
    expect(flight.held.size).toBe(1)
    // macOS sends no keyup for a letter released while Command is down.
    act(() => {
      fireEvent.keyDown(document.body, { key: 'Meta', code: 'MetaLeft', metaKey: true })
      fireEvent.keyUp(document.body, { key: 'Meta', code: 'MetaLeft' })
    })
    expect(flight.held.size).toBe(0)
    act(() => m.api().setFlyLatched(false))
  })
})

// WebKitGTK delivers a vertical wheel notch with Shift held as [93, 0].
describe('Shift plus wheel in WebKitGTK', () => {
  const notch = (canvas: HTMLElement, extra: WheelEventInit = {}): void => {
    act(() => {
      fireEvent.wheel(canvas, { deltaX: 93, deltaY: 0, shiftKey: true, clientX: 400, clientY: 300, ...extra })
    })
  }

  it('changes the field of view in the Zoom tool', () => {
    engine.webKitGtk = true
    const m = mount('Zoom')
    const before = m.api().getCameraState().fovDeg
    notch(m.canvas)
    expect(m.api().getCameraState().fovDeg).toBeGreaterThan(before)
  })

  it('does not take a horizontal scroll for it in other engines', () => {
    const m = mount('Zoom')
    const before = m.api().getCameraState().fovDeg
    notch(m.canvas)
    expect(m.api().getCameraState().fovDeg).toBe(before)
  })

  it('sets the flight speed while sprinting', () => {
    engine.webKitGtk = true
    const wheel = vi.spyOn(FlyIntegrator.prototype, 'wheel')
    const m = mount('Select')
    act(() => m.api().setFlyLatched(true))
    // Ctrl makes a latched wheel the speed without a pointer lock.
    notch(m.canvas, { ctrlKey: true })
    expect(wheel).toHaveBeenCalledWith(93, 0)
  })
})
