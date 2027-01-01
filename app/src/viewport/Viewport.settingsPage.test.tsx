/**
 * The viewport under the Settings page (settings overhaul D30): no key reaches
 * the tool or the camera while the page is up. The REAL `Viewport` over the
 * REAL kernel, as in Viewport.busy.test.tsx; the page is stood in for by its
 * `data-settings-page` marker, which is what the listeners ask for. Every
 * case first shows that the key does act without the page.
 */

import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { LineTool } from '../tools/LineTool'
import { ScaleTool } from '../tools/ScaleTool'
import { PushPullTool } from '../tools/PushPullTool'
import { PaintTool } from '../tools/PaintTool'
import { TapeMeasureTool } from '../tools/TapeMeasureTool'
import { toolRegistration } from '../tools/registrations'
import { requiresPreview } from '../test/requiresPreview'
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
  document.querySelectorAll('[data-settings-page]').forEach((e) => e.remove())
  vi.restoreAllMocks()
})

let seq = 0

function mount(tool: string): () => ViewportApi {
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  const props = { wasmScene: new Scene() as unknown as WasmScene, apiRef }
  const view = render(<Viewport {...props} activeTool="Select" activeToolSeq={++seq} />)
  if (tool !== 'Select') view.rerender(<Viewport {...props} activeTool={tool} activeToolSeq={++seq} />)
  if (apiRef.current === null) throw new Error('the viewport did not mount')
  return () => apiRef.current!
}

function openPage(): void {
  const page = document.createElement('div')
  page.setAttribute('data-settings-page', '')
  document.body.appendChild(page)
}

const key = (k: string, init: KeyboardEventInit = {}): boolean => fireEvent.keyDown(document.body, { key: k, ...init })
const keyUp = (k: string, init: KeyboardEventInit = {}): boolean => fireEvent.keyUp(document.body, { key: k, ...init })
const tap = (): void => {
  key('Control', { ctrlKey: true })
  keyUp('Control')
}

/** Runs `press` with no page, then under one; `seen` must see only the first. */
function onlyWithoutPage(seen: ReturnType<typeof vi.fn>, press: () => void): void {
  seen.mockClear()
  press()
  expect(seen).toHaveBeenCalled()
  openPage()
  seen.mockClear()
  press()
  expect(seen).not.toHaveBeenCalled()
}

describe('D30: no key reaches the viewport or the tool under the Settings page', () => {
  it('a tool key', () => {
    const onKey = vi.spyOn(LineTool.prototype, 'onKey')
    mount('Line')
    onlyWithoutPage(onKey as never, () => key('ArrowUp'))
  })

  it('Shift', () => {
    const held = vi.fn()
    const real = LineTool.prototype.setShiftHeld
    vi.spyOn(LineTool.prototype, 'setShiftHeld').mockImplementation(function (this: LineTool, on: boolean) {
      if (on) held()
      real.call(this, on)
    })
    mount('Line')
    onlyWithoutPage(held, () => {
      key('Shift', { shiftKey: true })
      keyUp('Shift')
    })
  })

  it('a Control tap on Scale', () => {
    const toggle = vi.spyOn(ScaleTool.prototype, 'toggleCenterAnchor')
    mount('Scale')
    onlyWithoutPage(toggle as never, tap)
  })

  it('a Control tap on Push/Pull', () => {
    const toggle = vi.spyOn(PushPullTool.prototype, 'toggleExtrudeAsNew')
    mount('Push/Pull')
    onlyWithoutPage(toggle as never, tap)
  })

  it('Control held on Tape Measure', () => {
    const suppressed = vi.fn()
    vi.spyOn(TapeMeasureTool.prototype, 'setGuideCreationSuppressed').mockImplementation((on: boolean) => {
      if (on) suppressed()
    })
    mount('Tape Measure')
    onlyWithoutPage(suppressed, () => {
      key('Control', { ctrlKey: true })
      keyUp('Control')
    })
  })

  it('Alt on Paint', () => {
    const sampling = vi.fn()
    vi.spyOn(PaintTool.prototype, 'setEyedropper').mockImplementation((on: boolean) => {
      if (on) sampling()
    })
    mount('Paint')
    onlyWithoutPage(sampling, () => {
      key('Alt', { altKey: true })
      keyUp('Alt')
    })
  })

  it('a registered tool’s key hook', (ctx) => {
    requiresPreview(ctx, 'fillet')
    const hook = vi.spyOn(toolRegistration('Fillet')!, 'onKeyDown' as never)
    mount('Fillet')
    onlyWithoutPage(hook as never, () => key('Alt', { altKey: true }))
  })

  it('the Fly keys, and Escape out of Fly', () => {
    const api = mount('Select')
    act(() => api().setFlyLatched(true))
    openPage()
    // Flying consumes these (preventDefault); under the page it does not.
    expect(key('w', { code: 'KeyW' })).toBe(true)
    expect(key('Escape')).toBe(true)
    expect(api().getFlyState().mode).toBe('latched')
    document.querySelector('[data-settings-page]')!.remove()
    expect(key('w', { code: 'KeyW' })).toBe(false)
    keyUp('w', { code: 'KeyW' })
    act(() => void key('Escape'))
    expect(api().getFlyState().mode).toBe('off')
  })
})
