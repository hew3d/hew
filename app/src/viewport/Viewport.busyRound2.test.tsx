/**
 * Round 2 of the lost-actions review (D9 to D13): modifiers held across busy,
 * the notice pulse for keys nothing blocked, a release dropped while busy, and
 * the host typed buffer's cap and blur. Same harness as Viewport.busy.test.tsx:
 * the REAL Viewport over the REAL kernel, DOM events only.
 */

import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { getBusyPulse, setBusy } from '../api/busyState'
import { MoveTool } from '../tools/MoveTool'
import { PaintTool } from '../tools/PaintTool'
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

beforeEach(() => {
  abortHold = null
  setBusy(null)
})
afterEach(() => {
  setBusy(null)
  vi.restoreAllMocks()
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

const HOLD = 'dev.hold'

/** Opens a plugin compound on the kernel, as the app's forward does, and
 *  returns what aborts it. */
function holdKernel(scene: Scene): () => void {
  scene.register_plugin_commands(
    HOLD,
    JSON.stringify([{ id: 'hold', class: 'mutating', summary: 'Holds the document.', label: 'Holding', permission: 'model.write' }]),
  )
  const conn = scene.api_plugin_connection_open(
    JSON.stringify({ ceiling: 'core', permissions: ['model.write'], plugin: HOLD, app: null, document: null }),
  )
  scene.api_dispatch(conn, '{"jsonrpc":"2.0","id":0,"method":"hew.meta.hello","params":{"protocol":1}}')
  scene.api_dispatch(conn, '{"jsonrpc":"2.0","id":1,"method":"hew.doc.attach","params":{}}')
  const answer = scene.api_dispatch(conn, `{"jsonrpc":"2.0","id":2,"method":"${HOLD}.hold","params":{}}`)
  const forward = (JSON.parse(answer ?? '{}') as { pending?: { token?: number } }).pending?.token
  if (forward === undefined) throw new Error(`the hold command did not forward: ${answer}`)
  const token = scene.compound_begin(conn, BigInt(forward))
  return () => scene.compound_abort(token)
}

function setStore(): void {
  act(() => {
    setBusy({ plugin: HOLD, pluginName: 'Hold', label: 'Holding', startedAt: 0, cancel: () => {} })
  })
}

let abortHold: (() => void) | null = null

/** A plugin command starts: the kernel is held, then the store says so. */
function hold(m: Mounted): void {
  abortHold = holdKernel(m.scene)
  expect(m.scene.busy()).toBe(true)
  setStore()
}

function release(): void {
  abortHold?.()
  abortHold = null
  act(() => setBusy(null))
}

type At = [number, number]
const CENTER: At = [400, 300]
const LEFT_OF: At = [300, 380]
const RIGHT_OF: At = [520, 420]

function pointer(m: Mounted, type: 'pointerdown' | 'pointermove' | 'pointerup', [x, y]: At, button = 0, buttons?: number): void {
  const held = type === 'pointerup' ? 0 : button === 1 ? 4 : 1
  const ev = new MouseEvent(type, {
    bubbles: true,
    cancelable: true,
    clientX: x,
    clientY: y,
    button: type === 'pointermove' && buttons === 0 ? -1 : button,
    buttons: buttons ?? held,
  })
  Object.defineProperties(ev, { pointerId: { value: 1 }, pointerType: { value: 'mouse' }, isPrimary: { value: true } })
  act(() => {
    m.canvas.dispatchEvent(ev)
  })
}

function click(m: Mounted, at: At): void {
  pointer(m, 'pointermove', at, 0, 0)
  pointer(m, 'pointerdown', at)
  pointer(m, 'pointerup', at)
}

function key(k: string, init: KeyboardEventInit = {}): void {
  fireEvent.keyDown(document.body, { key: k, ...init })
}

function keyUp(k: string, init: KeyboardEventInit = {}): void {
  fireEvent.keyUp(document.body, { key: k, ...init })
}

const undoSteps = (m: Mounted): number => m.scene.history_memory().undo_steps()

const lastMeasurement = (m: Mounted): string | undefined => m.measurement.mock.calls.at(-1)?.[0] as string | undefined

/** The pulses `act` causes. */
function pulsesFrom(run: () => void): number {
  const before = getBusyPulse()
  run()
  return getBusyPulse() - before
}

/** A Line anchored at `LEFT_OF`, its rubber band reaching `RIGHT_OF`. */
function anchoredLine(): Mounted {
  const m = mount('Line')
  click(m, LEFT_OF)
  pointer(m, 'pointermove', RIGHT_OF, 0, 0)
  expect(m.api().isCapturingInput('5')).toBe(true)
  return m
}


const marqueeShown = (m: Mounted): boolean =>
  (m.container.querySelector('[data-testid="viewport-marquee-overlay"]') as HTMLElement).style.display !== 'none'

function modPointerMove(m: Mounted, [x, y]: At, mods: { shiftKey?: boolean; altKey?: boolean }): void {
  const ev = new MouseEvent('pointermove', { bubbles: true, cancelable: true, clientX: x, clientY: y, button: -1, buttons: 0, ...mods })
  Object.defineProperties(ev, { pointerId: { value: 1 }, pointerType: { value: 'mouse' }, isPrimary: { value: true } })
  act(() => {
    m.canvas.dispatchEvent(ev)
  })
}

function modKey(type: 'keyDown' | 'keyUp', k: string, init: KeyboardEventInit = {}): void {
  act(() => {
    fireEvent[type](document.body, { key: k, ...init })
  })
}

// ------------------------------------------------------------------ D9

describe('D9: a modifier still held when busy ends takes effect', () => {
  it('Shift held across busy reaches Move on the next event carrying shiftKey', () => {
    const setShift = vi.spyOn(MoveTool.prototype, 'setShiftHeld')
    const m = mount('Move')
    hold(m)
    modKey('keyDown', 'Shift', { shiftKey: true })
    expect(setShift).not.toHaveBeenCalledWith(true)
    release()
    modPointerMove(m, CENTER, { shiftKey: true })
    expect(setShift).toHaveBeenCalledWith(true)
  })

  it('Alt held across busy arms the Paint eyedropper on the next event carrying altKey', () => {
    const eye = vi.spyOn(PaintTool.prototype, 'setEyedropper')
    const m = mount('Paint')
    hold(m)
    modKey('keyDown', 'Alt', { altKey: true })
    expect(eye).not.toHaveBeenCalledWith(true)
    release()
    modPointerMove(m, CENTER, { altKey: true })
    expect(eye).toHaveBeenCalledWith(true)
  })
})

// ------------------------------------------------------------------ D10 / D13

describe('D10/D13: no pulse for keys nothing blocked', () => {
  const cleanup: HTMLElement[] = []
  afterEach(() => {
    for (const e of cleanup.splice(0)) e.remove()
  })
  function add<T extends HTMLElement>(el: T): T {
    document.body.appendChild(el)
    cleanup.push(el)
    return el
  }

  it('control: a bare letter on the page while busy pulses once', () => {
    const m = mount('Select')
    hold(m)
    expect(pulsesFrom(() => key('q'))).toBe(1)
    expect(m.toast).not.toHaveBeenCalled()
  })

  it.each(['Tab', 'Enter'])('%s on a focused button does not pulse', (k) => {
    const m = mount('Select')
    const button = add(document.createElement('button'))
    button.focus()
    hold(m)
    expect(pulsesFrom(() => { fireEvent.keyDown(button, { key: k }) })).toBe(0)
  })

  // Superseded expectation (lead ruling, fix round 3): a plain button does
  // not consume arrow keys, so the model key must still pulse.
  it.each(['ArrowDown', 'Home', 'PageUp'])('%s on a focused plain button pulses', (k) => {
    const m = mount('Select')
    const button = add(document.createElement('button'))
    button.focus()
    hold(m)
    expect(pulsesFrom(() => { fireEvent.keyDown(button, { key: k }) })).toBe(1)
  })

  it.each(['tab', 'menuitem', 'option', 'treeitem', 'slider', 'radio', 'spinbutton'])(
    'ArrowDown on a focused role=%s widget does not pulse',
    (role) => {
      const m = mount('Select')
      const el = add(document.createElement('div'))
      el.setAttribute('role', role)
      el.tabIndex = 0
      el.focus()
      hold(m)
      expect(pulsesFrom(() => { fireEvent.keyDown(el, { key: 'ArrowDown' }) })).toBe(0)
    },
  )

  it('Escape in a focused text field does not pulse', () => {
    const m = mount('Select')
    const input = add(document.createElement('input'))
    input.focus()
    hold(m)
    expect(pulsesFrom(() => { fireEvent.keyDown(input, { key: 'Escape' }) })).toBe(0)
  })

  it('Escape with a dialog open does not pulse', () => {
    const m = mount('Select')
    const dialog = add(document.createElement('div'))
    dialog.setAttribute('role', 'dialog')
    hold(m)
    expect(pulsesFrom(() => key('Escape'))).toBe(0)
  })

  it('auto-repeat of a blocked key pulses once, not per repeat', () => {
    const m = mount('Select')
    hold(m)
    expect(pulsesFrom(() => key('q'))).toBe(1)
    expect(pulsesFrom(() => { key('q', { repeat: true }); key('q', { repeat: true }); key('q', { repeat: true }) })).toBe(0)
    expect(m.toast).not.toHaveBeenCalled()
  })
})

// ------------------------------------------------------------------ D11

describe('D11: a release dropped while busy leaves no armed gesture', () => {
  it('a marquee armed before the hold is cleared by the dropped release (store not yet flipped)', () => {
    const m = mount('Select')
    pointer(m, 'pointermove', LEFT_OF, 0, 0)
    pointer(m, 'pointerdown', LEFT_OF)
    pointer(m, 'pointermove', RIGHT_OF)
    expect(marqueeShown(m)).toBe(true)
    abortHold = holdKernel(m.scene) // the kernel is held; the store has not said so, so cancelForBusy has not run
    expect(m.scene.busy()).toBe(true)
    pointer(m, 'pointerup', RIGHT_OF)
    expect(marqueeShown(m)).toBe(false)
  })

  it('and a later move with no button down does not resume the rubber band', () => {
    const m = mount('Select')
    pointer(m, 'pointermove', LEFT_OF, 0, 0)
    pointer(m, 'pointerdown', LEFT_OF)
    pointer(m, 'pointermove', RIGHT_OF)
    abortHold = holdKernel(m.scene)
    pointer(m, 'pointerup', RIGHT_OF)
    abortHold()
    abortHold = null
    pointer(m, 'pointermove', CENTER) // a stale armed marquee would still be tracking (buttons still 1 on this move)
    expect(marqueeShown(m)).toBe(false)
  })
})

// ------------------------------------------------------------------ D12

describe('D12: the host typed buffer is capped and clears when focus leaves', () => {
  it('is capped at 24 characters', () => {
    const m = mount('Select')
    for (let i = 0; i < 40; i++) key('7')
    const shownText = m.measurement.mock.calls.at(-1)?.[0] as string
    expect(shownText.length).toBeLessThanOrEqual(24)
    expect(shownText.length).toBeGreaterThan(0)
  })

  it('clears on a window blur', () => {
    const m = mount('Select')
    key('7')
    expect(m.api().isCapturingInput('5')).toBe(true)
    act(() => {
      fireEvent.blur(window)
    })
    expect(m.api().isCapturingInput('5')).toBe(false)
    expect(m.measurement.mock.calls.at(-1)?.[0]).toBe('')
  })

  it('clears when focus moves from the canvas to another control', () => {
    const m = mount('Select')
    m.canvas.tabIndex = 0
    m.canvas.focus()
    key('7')
    expect(m.api().isCapturingInput('5')).toBe(true)
    const button = document.createElement('button')
    document.body.appendChild(button)
    act(() => {
      button.focus()
    })
    try {
      expect(m.api().isCapturingInput('5')).toBe(false)
      expect(m.api().isCapturingInput('Enter')).toBe(false)
      expect(m.measurement.mock.calls.at(-1)?.[0]).toBe('')
    } finally {
      button.remove()
    }
  })
})
