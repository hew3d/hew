/**
 * Audit reproduction for the hover hint beside the cursor. Mounts the REAL
 * `Viewport` over the REAL compiled kernel (the harness of
 * Viewport.undoEnds.test.tsx). Asserts the behavior a person should see and
 * fails today.
 */

import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { act, fireEvent, render } from '@testing-library/react'
import { beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import Viewport, { type ViewportApi } from './Viewport'

vi.mock('../platform', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../platform')>()
  return { ...actual, isMac: true, COPY_MODIFIER_KEY: 'Alt', COPY_MODIFIER_LABEL: 'Option' }
})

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


function pointerMove(canvas: HTMLCanvasElement, x: number, y: number): void {
  const ev = new MouseEvent('pointermove', { bubbles: true, cancelable: true, clientX: x, clientY: y, button: -1, buttons: 0 })
  Object.defineProperties(ev, { pointerId: { value: 1 }, pointerType: { value: 'mouse' }, isPrimary: { value: true } })
  act(() => {
    canvas.dispatchEvent(ev)
  })
}

describe('Viewport audit', () => {
  // B13
  it('the cursor does not say Locked over a locked object that a copy will take', () => {
    const scene = new Scene()
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    const c: Array<[number, number]> = [[-1.5, -1.5], [1.5, -1.5], [1.5, 1.5], [-1.5, 1.5]]
    for (let i = 0; i < 4; i++) {
      const a = c[i]
      const b = c[(i + 1) % 4]
      scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
    }
    const box = scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
    scene.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([box]), true)

    const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
    const inference = vi.fn()
    const props = {
      wasmScene: scene as unknown as WasmScene,
      selectedIds: [],
      apiRef,
      onInferenceChange: inference,
    }
    const view = render(<Viewport {...props} activeTool="Select" activeToolSeq={1} />)
    view.rerender(<Viewport {...props} activeTool="Move" activeToolSeq={2} />)
    const canvas = view.container.querySelector('canvas')!
    const hint = () => (inference.mock.calls.at(-1)?.[0] as { hint?: string } | null | undefined)?.hint ?? ''

    pointerMove(canvas, 400, 300)
    expect(hint()).toContain('Locked') // plain Move: the object cannot be moved
    fireEvent.keyDown(document.body, { key: 'Alt' }) // copy: a locked object may be copied
    pointerMove(canvas, 401, 300)
    expect(hint()).not.toContain('Locked')
  })
})
