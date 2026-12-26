/**
 * The reference edge in the real `Viewport` over the real compiled kernel
 * (the harness of Viewport.undoEnds.test.tsx): the status hint names the
 * magenta reference exactly while the gesture has one it can snap to.
 */

import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { act, render } from '@testing-library/react'
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { REFERENCE_EDGE_DWELL_MS } from '../tools/referenceEdge'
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
  vi.useRealTimers()
})

function mount(tool: string) {
  const scene = new Scene()
  // A 3 x 3 x 1 box about the origin.
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[-1.5, -1.5], [1.5, -1.5], [1.5, 1.5], [-1.5, 1.5]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  const hint = vi.fn()
  const props = {
    wasmScene: scene as unknown as WasmScene,
    selectedIds: [],
    apiRef,
    onToolHint: hint,
  }
  const view = render(<Viewport {...props} activeTool="Select" activeToolSeq={1} />)
  view.rerender(<Viewport {...props} activeTool={tool} activeToolSeq={2} />)
  const canvas = view.container.querySelector('canvas')!
  const caught = () => String(hint.mock.calls.at(-1)?.[0] ?? '').includes('magenta')
  return { canvas, api: () => apiRef.current!, caught }
}

type At = [number, number]
const CENTER: At = [400, 300]

/** Screen pixel of a world point under the viewport's home camera (jsdom
 *  lays nothing out, so the 800x600 stub and the 45 degree home view). */
function project(x: number, y: number, z: number): At {
  const cam = new THREE.PerspectiveCamera(45, 800 / 600, 0.1, 1000)
  cam.up.set(0, 0, 1)
  cam.position.set(3.5, -3.0, 2.5)
  cam.lookAt(0, 0, 0)
  cam.updateMatrixWorld()
  cam.updateProjectionMatrix()
  const v = new THREE.Vector3(x, y, z).project(cam)
  return [Math.round((v.x + 1) * 400), Math.round((1 - v.y) * 300)]
}
const AWAY: At = [5, 5]

function pointer(m: Mounted, type: 'pointerdown' | 'pointermove' | 'pointerup', [x, y]: At, buttons?: number): void {
  const held = type === 'pointerup' ? 0 : 1
  const ev = new MouseEvent(type, {
    bubbles: true,
    cancelable: true,
    clientX: x,
    clientY: y,
    button: type === 'pointermove' && buttons === 0 ? -1 : 0,
    buttons: buttons ?? held,
  })
  Object.defineProperties(ev, { pointerId: { value: 1 }, pointerType: { value: 'mouse' }, isPrimary: { value: true } })
  act(() => {
    m.canvas.dispatchEvent(ev)
  })
}

function click(m: Mounted, at: At): void {
  pointer(m, 'pointermove', at, 0)
  pointer(m, 'pointerdown', at)
  pointer(m, 'pointerup', at)
}


/** Rest the pointer for `ms`. */
function rest(ms: number = REFERENCE_EDGE_DWELL_MS): void {
  act(() => { vi.advanceTimersByTime(ms) })
}

type Mounted = ReturnType<typeof mount>

/** Start a gesture with a click on the ground beside the box. */
function start(m: Mounted): void {
  vi.useFakeTimers()
  click(m, project(2.5, -1, 0))
}

describe('the reference edge in the viewport', () => {
  it('an edge rested on is caught and named in the hint', () => {
    const m = mount('Line')
    start(m)
    pointer(m, 'pointermove', project(0.5, -1.5, 1), 0)
    rest()
    expect(m.caught()).toBe(true)
  })

  it('leaving the canvas ends the dwell: nothing is caught', () => {
    const m = mount('Line')
    start(m)
    pointer(m, 'pointermove', project(0.5, -1.5, 1), 0)
    rest(REFERENCE_EDGE_DWELL_MS / 2)
    act(() => {
      m.canvas.dispatchEvent(new MouseEvent('pointerleave', { clientX: -5, clientY: -5 }))
    })
    rest()
    expect(m.caught()).toBe(false)
  })

  it('undo drops the reference, which may be the line it took away', () => {
    const m = mount('Line')
    start(m)
    click(m, project(1.9, 1, 0))
    pointer(m, 'pointermove', project(2.32, -0.4, 0), 0)
    rest()
    expect(m.caught()).toBe(true)
    act(() => { m.api().runUndo() })
    pointer(m, 'pointermove', AWAY, 0)
    expect(m.caught()).toBe(false)
  })

  it('an edge a rectangle cannot snap to is neither caught nor named', () => {
    const m = mount('Rectangle')
    start(m)
    // Along X: a rectangle's corner on a line along it, or square to it,
    // would leave the rectangle flat.
    pointer(m, 'pointermove', project(0.5, -1.5, 1), 0)
    rest()
    expect(m.caught()).toBe(false)
  })
})

/** A keydown on the window, as the browser sends it. */
function press(key: string, code: string, shiftKey: boolean): void {
  act(() => {
    window.dispatchEvent(new KeyboardEvent('keydown', { key, code, shiftKey, bubbles: true, cancelable: true }))
  })
}

describe('a typed value while Shift holds a direction', () => {
  function typed(shift: boolean, keys: Array<[string, string]>): number[][] {
    const m = mount('Line')
    start(m)
    pointer(m, 'pointermove', project(2.5, 0.5, 0), 0)
    const added = vi.spyOn(Scene.prototype, 'draft_add_segment')
    if (shift) press('Shift', 'ShiftLeft', true)
    for (const [key, code] of keys) press(key, code, shift)
    press('Enter', 'Enter', shift)
    const out = added.mock.calls.map((c) => c.slice(1) as number[])
    added.mockRestore()
    return out
  }
  const length = (s: number[]) => Math.hypot(s[3] - s[0], s[4] - s[1], s[5] - s[2])

  it('digits, the decimal point and a comma layout arrive by their keys', () => {
    // US Shift+1, Shift+period, Shift+5.
    const [seg] = typed(true, [['!', 'Digit1'], ['>', 'Period'], ['%', 'Digit5']])
    expect(length(seg)).toBeCloseTo(1.5, 9)
  })

  it('the keypad enters its digit', () => {
    const [seg] = typed(true, [['2', 'Numpad2']])
    expect(length(seg)).toBeCloseTo(2, 9)
  })

  it('with no lock a shifted character stays as typed', () => {
    const m = mount('Line')
    start(m)
    pointer(m, 'pointermove', project(2.5, 0.5, 0), 0)
    const added = vi.spyOn(Scene.prototype, 'draft_add_segment')
    press('@', 'Digit2', true)
    press('Enter', 'Enter', false)
    expect(added).not.toHaveBeenCalled()
    added.mockRestore()
  })
})
