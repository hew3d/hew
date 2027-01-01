/**
 * A navigation device (a 3D mouse) moving the REAL `Viewport`'s camera over
 * the REAL compiled kernel; only three's `WebGLRenderer` is replaced. Reports
 * go in where a reader puts them (`input/navigationDevice.ts`).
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
import { reportMotion, AT_REST, type V3 } from '../input/navigationDevice'
import { getSpaceMouseSettings, setSpaceMouseSettings, DEFAULT_SPACE_MOUSE_SETTINGS } from '../settings/spaceMouse'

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


const wait = (ms: number) => new Promise((r) => setTimeout(r, ms))
/** Holds the cap deflected for a while, then lets it go. */
async function push(t: V3, r: V3, ms = 200) {
  await act(async () => {
    reportMotion({ t, r })
    await wait(ms)
    reportMotion(AT_REST)
    await wait(40)
  })
}
type Pose = { eye: number[]; target: number[] }
const sub = (a: number[], b: number[]) => a.map((v, i) => v - b[i])
const len = (a: number[]) => Math.hypot(...a)
const polarDeg = (s: Pose) => {
  const d = sub(s.eye, s.target)
  return (Math.acos(d[2] / len(d)) * 180) / Math.PI
}
const forward = (s: Pose) => {
  const d = sub(s.target, s.eye)
  return d.map((v) => v / len(d))
}
const angleDeg = (a: number[], b: number[]) => (Math.acos(Math.min(1, a[0] * b[0] + a[1] * b[1] + a[2] * b[2])) * 180) / Math.PI
const liveCamera = () => orbit.current!.object as unknown as THREE.PerspectiveCamera

beforeEach(() => {
  vi.spyOn(document, 'hasFocus').mockReturnValue(true)
  setSpaceMouseSettings(DEFAULT_SPACE_MOUSE_SETTINGS)
})

describe('a navigation device, horizon locked', () => {
  it('pans from the Top view without tilting it', async () => {
    const { api } = mount('Select')
    act(() => api().setCamera([0, -0.01, 10], [0, 0, 0], [0, 0, 1], 45))
    const before = api().getCameraState()
    await push([200, 0, 0], [0, 0, 0])
    const after = api().getCameraState()
    expect(len(sub(before.target, after.target))).toBeGreaterThan(0.01)
    expect(polarDeg(after)).toBeCloseTo(polarDeg(before), 4)
  })

  it('keeps the heading of a plan view stored with its own up', async () => {
    const { api } = mount('Select')
    act(() => api().applyCameraState({ projection: 'perspective', fovDeg: 45, eye: [0, 0, 10], target: [0, 0, 0], up: [1, 0, 0] }))
    await push([200, 0, 0], [0, 0, 0])
    // The top of the screen is +X, so its right is -Y: the model goes right, the camera toward +Y.
    const { target } = api().getCameraState()
    expect(target[1]).toBeGreaterThan(0.01)
    expect(Math.abs(target[0])).toBeLessThan(0.02 * target[1])
  })

  it('zooms a parallel view by its height and leaves the eye where it is', async () => {
    const { api } = mount('Select')
    act(() => api().setCamera([0, -10, 5], [0, 0, 0], [0, 0, 1], 45, 'parallel'))
    const before = api().getCameraState()
    await push([0, 200, 0], [0, 0, 0])
    const after = api().getCameraState()
    expect(after.parallelHeight).toBeLessThan(before.parallelHeight * 0.99)
    expect(len(sub(before.eye, after.eye))).toBeLessThan(1e-6)
  })

  it.each(['Walk', 'Look Around', 'Position Camera'])('does not swing the view under %s, whose pose left the orbit target behind', async (tool) => {
    const { api } = mount(tool)
    expect(orbit.current!.enabled).toBe(false)
    // As the tool does: pose the camera and leave `controls.target` alone.
    const camera = liveCamera()
    camera.position.set(3, -8, 1.7)
    camera.up.set(0, 0, 1)
    camera.lookAt(50, 20, 1.7)
    camera.updateMatrixWorld()
    const before = api().getCameraState()
    await push([5, 0, 0], [0, 0, 0], 60)
    const after = api().getCameraState()
    expect(len(sub(before.eye, after.eye))).toBeGreaterThan(0)
    expect(angleDeg(forward(before), forward(after))).toBeLessThan(0.01)
  })

  it('leaves a view that is upside down upside down', async () => {
    const { api } = mount('Select')
    act(() => api().applyCameraState({ projection: 'perspective', fovDeg: 45, eye: [0, -10, 5], target: [0, 0, 0], up: [0, 0, -1] }))
    await push([50, 0, 0], [0, 0, 50])
    expect(api().getCameraState().up[2]).toBe(-1)
  })
})

describe('a navigation device', () => {
  it('rolls the view with the horizon free, and a saved camera is level all the same', async () => {
    const { api } = mount('Select')
    setSpaceMouseSettings({ ...getSpaceMouseSettings(), lockHorizon: false })
    await push([0, 0, 0], [0, 300, 0])
    expect(Math.abs(liveCamera().up.z - 1)).toBeGreaterThan(1e-4)
    expect(api().getCameraState().up).toEqual([0, 0, 1])
  })

  it('moves nothing in a window without the focus, or behind the Settings page or a dialog', async () => {
    const { api } = mount('Select')
    const start = api().getCameraState().eye
    const moved = () => len(sub(api().getCameraState().eye, start))
    vi.spyOn(document, 'hasFocus').mockReturnValue(false)
    await push([200, 0, 0], [0, 0, 0])
    expect(moved()).toBeLessThan(1e-9)
    vi.spyOn(document, 'hasFocus').mockReturnValue(true)
    for (const cover of ['<div data-settings-page=""></div>', '<div role="dialog"></div>']) {
      const holder = document.createElement('div')
      holder.innerHTML = cover
      document.body.append(holder)
      await push([200, 0, 0], [0, 0, 0])
      holder.remove()
      expect(moved(), cover).toBeLessThan(1e-9)
    }
    await push([200, 0, 0], [0, 0, 0])
    expect(moved()).toBeGreaterThan(0.01)
  })
})
