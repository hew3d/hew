import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import Viewport, { type ViewportApi } from './Viewport'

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

import { TextPlaceTool, type TextPlacement } from '../tools/TextPlaceTool'
import { makeBox } from '../tools/staleGesture.kit'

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
afterEach(() => {
  vi.restoreAllMocks()
})

const PLACEMENT: TextPlacement = {
  contours: [{ points: [[0, 0], [1, 0], [1, 1], [0, 1]], fill: true, glyphIndex: 0 }],
  scale: 0.1,
  depth: 0.05,
  name: 'T',
}

function mount(setup: (scene: Scene) => void = () => {}) {
  const scene = new Scene()
  setup(scene)
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  const reverted = vi.fn()
  const view = render(
    <Viewport
      wasmScene={scene as unknown as WasmScene}
      apiRef={apiRef}
      onMeasurement={vi.fn()}
      onToast={vi.fn()}
      onToolReverted={reverted}
      activeTool="Select"
      activeToolSeq={1}
    />,
  )
  const canvas = view.container.querySelector('canvas')!
  return { scene, canvas, reverted, api: () => apiRef.current! }
}

const escape = () => act(() => { fireEvent.keyDown(document.body, { key: 'Escape' }) })

function placedOnClick(canvas: HTMLCanvasElement): boolean {
  const down = vi.spyOn(TextPlaceTool.prototype, 'onPointerDown').mockImplementation(() => {})
  act(() => {
    fireEvent.pointerDown(canvas, { button: 0, clientX: 400, clientY: 300, pointerId: 1 })
    fireEvent.pointerUp(canvas, { button: 0, clientX: 400, clientY: 300, pointerId: 1 })
  })
  return down.mock.calls.length > 0
}

describe('an armed 3D Text placement', () => {
  it('GUARD takes a canvas click while armed', () => {
    const m = mount()
    act(() => m.api().armTextPlacement(PLACEMENT))
    expect(placedOnClick(m.canvas)).toBe(true)
  })

  it('ends on one Escape and hands back Select', () => {
    const m = mount()
    act(() => m.api().armTextPlacement(PLACEMENT))
    escape()
    expect(m.reverted).toHaveBeenCalledTimes(1)
    expect(placedOnClick(m.canvas)).toBe(false)
  })

  it('takes Escape before an open group does, which stays open', () => {
    const m = mount((scene) => { makeBox(scene) })
    act(() => {
      const group = m.scene.group_nodes(new Uint8Array([0]), new BigUint64Array([m.scene.object_ids()[0]]))
      m.api().refreshScene()
      m.api().runOpenGroupSession(group)
    })
    expect(m.api().sessionStack()).toHaveLength(1)
    act(() => m.api().armTextPlacement(PLACEMENT))
    escape()
    expect(m.reverted).toHaveBeenCalledTimes(1)
    expect(m.api().sessionStack()).toHaveLength(1)
  })

  it('ends when a component is opened, where text cannot be placed', () => {
    const m = mount((scene) => {
      const box = makeBox(scene)
      scene.make_component(new Uint8Array([0]), new BigUint64Array([box]))
    })
    act(() => m.api().armTextPlacement(PLACEMENT))
    act(() => { m.api().runOpenExplodeSession(m.scene.instance_ids()[0]) })
    expect(m.api().sessionStack()).toHaveLength(1)
    expect(m.reverted).toHaveBeenCalledTimes(1)
    expect(placedOnClick(m.canvas)).toBe(false)
  })
})
