/**
 * Position Camera through the real Viewport: a plain click on the ground
 * stands there looking level, and a press whose release is lost stops moving
 * the camera.
 */

import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, render } from '@testing-library/react'
import { beforeAll, describe, expect, it, vi } from 'vitest'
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

const here = dirname(fileURLToPath(import.meta.url))

beforeAll(async () => {
  const wasmBytes = await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: wasmBytes })
  vi.stubGlobal('ResizeObserver', class {
    observe() {}
    unobserve() {}
    disconnect() {}
  })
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

function mount() {
  const scene = new Scene()
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  const host = (tool: string, n: number) => (
    <Viewport wasmScene={scene as unknown as WasmScene} apiRef={apiRef} activeTool={tool} activeToolSeq={n} />
  )
  const view = render(host('Select', 1))
  view.rerender(host('Position Camera', 2))
  const canvas = view.container.querySelector('canvas')!
  return { canvas, api: () => apiRef.current! }
}

type At = [number, number]

function pointer(canvas: HTMLCanvasElement, type: string, [x, y]: At, buttons: number): void {
  const ev = new MouseEvent(type, {
    bubbles: true,
    cancelable: true,
    clientX: x,
    clientY: y,
    button: type === 'pointermove' ? -1 : 0,
    buttons,
  })
  Object.defineProperties(ev, { pointerId: { value: 1 }, pointerType: { value: 'mouse' }, isPrimary: { value: true } })
  act(() => {
    canvas.dispatchEvent(ev)
  })
}

/** Below the middle of the view, so the ray meets the ground. */
const PRESS: At = [400, 450]

describe('Position Camera in the Viewport', () => {
  it('a plain click on the ground looks level', () => {
    const m = mount()
    pointer(m.canvas, 'pointermove', PRESS, 0)
    pointer(m.canvas, 'pointerdown', PRESS, 1)
    pointer(m.canvas, 'pointerup', PRESS, 0)
    const { eye, target } = m.api().getCameraState()
    expect(target[2]).toBeCloseTo(eye[2], 5)
  })

  it('hovering after a lost release does not move the camera', () => {
    const m = mount()
    pointer(m.canvas, 'pointermove', PRESS, 0)
    pointer(m.canvas, 'pointerdown', PRESS, 1)
    const before = m.api().getCameraState()
    pointer(m.canvas, 'pointermove', [200, 500], 0)
    pointer(m.canvas, 'pointermove', [600, 400], 0)
    const after = m.api().getCameraState()
    expect(after.eye).toEqual(before.eye)
    expect(after.target).toEqual(before.target)
  })
})
