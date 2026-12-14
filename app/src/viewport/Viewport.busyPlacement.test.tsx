/**
 * Fable's rulings on lost actions, batch 1, Q4g (D26): when busy begins, an
 * armed library or image placement ends the way Escape ends it. The code
 * must call the handler Escape runs (the tool's own `onKey`, as the key
 * router does) and must not dispatch a synthetic key event; a spent tool
 * left armed is not the result Escape gives.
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
import { setBusy } from '../api/busyState'
import Viewport, { type ViewportApi } from './Viewport'
import { setPreciseOrbit } from './orbitDragSwitch'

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

vi.mock('./orbitDragSwitch', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./orbitDragSwitch')>()
  return { ...actual, setPreciseOrbit: vi.fn(actual.setPreciseOrbit) }
})

import * as THREE from 'three'
import { LibraryPlaceTool } from '../tools/LibraryPlaceTool'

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
  setBusy(null)
})
afterEach(() => {
  setBusy(null)
  vi.restoreAllMocks()
  vi.mocked(setPreciseOrbit).mockClear()
})

// ------------------------------------------------------------------ harness

interface Mounted {
  scene: Scene
  canvas: HTMLCanvasElement
  container: HTMLElement
  api: () => ViewportApi
  measurement: ReturnType<typeof vi.fn>
  toast: ReturnType<typeof vi.fn>
  reverted: ReturnType<typeof vi.fn>
  cameraDrag: ReturnType<typeof vi.fn>
  precision: ReturnType<typeof vi.fn>
}

let seq = 0

function mount(tool: string, setup?: (scene: Scene) => void): Mounted {
  const scene = new Scene()
  setup?.(scene)
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  const measurement = vi.fn()
  const toast = vi.fn()
  const reverted = vi.fn()
  const cameraDrag = vi.fn()
  const precision = vi.fn()
  const props = {
    wasmScene: scene as unknown as WasmScene,
    apiRef,
    onMeasurement: measurement,
    onToast: toast,
    onToolReverted: reverted,
    onCameraDragChange: cameraDrag,
    onPrecisionChange: precision,
  }
  const view = render(<Viewport {...props} activeTool="Select" activeToolSeq={++seq} />)
  if (tool !== 'Select') view.rerender(<Viewport {...props} activeTool={tool} activeToolSeq={++seq} />)
  const canvas = view.container.querySelector('canvas')
  if (canvas === null || apiRef.current === null) throw new Error('the viewport did not mount')
  return {
    scene,
    canvas,
    container: canvas.parentElement!,
    api: () => apiRef.current!,
    measurement,
    toast,
    reverted,
    cameraDrag,
    precision,
  }
}


const HERE_LIB = (): Parameters<ViewportApi['armLibraryPlacement']>[0] => ({
  bytes: new Uint8Array([1]),
  sourceId: null,
  contentHash: null,
  displayName: 'Chair',
  ghost: new THREE.Group(),
  bboxMin: [0, 0, 0],
  bboxMax: [1, 1, 1],
})

const HERE_IMG = (): Parameters<ViewportApi['armImagePlacement']>[0] => ({
  bytes: new Uint8Array([1, 2, 3]),
  format: 1,
  name: 'photo',
  pixelWidth: 100,
  pixelHeight: 50,
})

function setStore(): void {
  act(() => {
    setBusy({ plugin: 'dev.hold', pluginName: 'Hold', label: 'Holding', startedAt: 0, cancel: () => {} })
  })
}

/** Keydown events that were dispatched to any target while `run` ran. */
function keyEventsDispatchedDuring(run: () => void): string[] {
  const seen: string[] = []
  const real = EventTarget.prototype.dispatchEvent
  const spy = vi.spyOn(EventTarget.prototype, 'dispatchEvent').mockImplementation(function (this: EventTarget, ev: Event) {
    if (ev.type === 'keydown' || ev.type === 'keyup') seen.push(`${ev.type}:${(ev as KeyboardEvent).key}`)
    return real.call(this, ev)
  })
  try {
    run()
  } finally {
    spy.mockRestore()
  }
  return seen
}

describe('D26: an armed placement ends when busy begins, as Escape ends it', () => {
  beforeEach(() => {
    URL.createObjectURL = vi.fn(() => 'blob:x')
    URL.revokeObjectURL = vi.fn()
  })

  it('a library placement: onDone(false), Select handed back, the app told, no key event dispatched', () => {
    const m = mount('Select')
    const done = vi.fn()
    act(() => m.api().armLibraryPlacement(HERE_LIB(), done))
    expect(m.reverted).not.toHaveBeenCalled()
    const keys = keyEventsDispatchedDuring(setStore)
    expect(keys).toEqual([])
    expect(done).toHaveBeenCalledTimes(1)
    expect(done).toHaveBeenCalledWith(false)
    // The result Escape gives: the user-finish path that restores Select.
    expect(m.reverted).toHaveBeenCalledTimes(1)
  })

  it('an image placement: the same', () => {
    const m = mount('Select')
    const done = vi.fn()
    act(() => m.api().armImagePlacement(HERE_IMG(), undefined, done))
    const keys = keyEventsDispatchedDuring(setStore)
    expect(keys).toEqual([])
    expect(done).toHaveBeenCalledTimes(1)
    expect(done).toHaveBeenCalledWith(false)
    expect(m.reverted).toHaveBeenCalledTimes(1)
  })

  it('reaches the same handler a real Escape reaches (tool.onKey), with the key Escape', () => {
    const lib = vi.spyOn(LibraryPlaceTool.prototype, 'onKey')
    const m = mount('Select')
    act(() => m.api().armLibraryPlacement(HERE_LIB(), vi.fn()))
    setStore()
    expect(lib).toHaveBeenCalledTimes(1)
    expect((lib.mock.calls[0][0] as KeyboardEvent).key).toBe('Escape')
  })

  it('a real Escape on an armed placement gives the same result (the reference)', () => {
    const m = mount('Select')
    const done = vi.fn()
    act(() => m.api().armLibraryPlacement(HERE_LIB(), done))
    act(() => {
      fireEvent.keyDown(document.body, { key: 'Escape' })
    })
    expect(done).toHaveBeenCalledWith(false)
    expect(m.reverted).toHaveBeenCalledTimes(1)
  })

  it('nothing is left armed: a placement armed again after busy ends works, and the old one fires nothing twice', () => {
    const m = mount('Select')
    const first = vi.fn()
    act(() => m.api().armLibraryPlacement(HERE_LIB(), first))
    setStore()
    act(() => setBusy(null))
    const second = vi.fn()
    act(() => m.api().armLibraryPlacement(HERE_LIB(), second))
    expect(first).toHaveBeenCalledTimes(1)
    expect(second).not.toHaveBeenCalled()
    expect(m.reverted).toHaveBeenCalledTimes(1)
  })

  it('busy beginning with no placement armed reverts nothing', () => {
    const m = mount('Select')
    setStore()
    expect(m.reverted).not.toHaveBeenCalled()
  })
})
