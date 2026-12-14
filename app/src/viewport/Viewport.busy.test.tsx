/**
 * The viewport while a plugin command holds the document
 * (docs/design/lost-actions.md D24 to D27, D45).
 *
 * Mounts the REAL `Viewport` over the REAL compiled kernel; only three's
 * `WebGLRenderer` is replaced, since jsdom has no WebGL. Input arrives as DOM
 * events on the canvas and the window. What is watched: the tools' own entry
 * points (prototype spies), the measurement box callback, the pulse counter,
 * the kernel's undo stack, and the container's classes.
 */

import { readdirSync, readFileSync } from 'node:fs'
import { readFile } from 'node:fs/promises'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, renderHook } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { getBusyPulse, setBusy } from '../api/busyState'
import { dispatchForwardedKey, type ForwardedKey } from '../keymap/forwarded'
import { useKeymapDispatch } from '../keymap/useKeymap'
import { LineTool } from '../tools/LineTool'
import { ScaleTool } from '../tools/ScaleTool'
import { PushPullTool } from '../tools/PushPullTool'
import { PaintTool } from '../tools/PaintTool'
import { TapeMeasureTool } from '../tools/TapeMeasureTool'
import { SelectTool } from '../tools/SelectTool'
import { WalkTool } from '../tools/WalkTool'
import { LookAroundTool } from '../tools/LookAroundTool'
import { PositionCameraTool } from '../tools/PositionCameraTool'
import { toolRegistration } from '../tools/registrations'
import { requiresPreview } from '../test/requiresPreview'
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

// ------------------------------------------------------------------ controls (not busy)

describe('the harness drives real gestures when nothing holds the document', () => {
  it('a Line press-drag-release draws one segment', () => {
    const m = mount('Line')
    pointer(m, 'pointermove', LEFT_OF, 0, 0)
    pointer(m, 'pointerdown', LEFT_OF)
    pointer(m, 'pointermove', RIGHT_OF)
    pointer(m, 'pointerup', RIGHT_OF)
    expect(undoSteps(m)).toBe(1)
  })

  it('a typed digit reaches an anchored Line', () => {
    const m = anchoredLine()
    key('5')
    expect(lastMeasurement(m)).toContain('5')
  })
})

// ------------------------------------------------------------------ D24

describe('D24: a left press with a model tool while busy', () => {
  it('does nothing and pulses', () => {
    const down = vi.spyOn(LineTool.prototype, 'onPointerDown')
    const m = mount('Line')
    pointer(m, 'pointermove', CENTER, 0, 0)
    hold(m)
    const pulses = pulsesFrom(() => pointer(m, 'pointerdown', CENTER))
    pointer(m, 'pointerup', CENTER)
    expect(down).not.toHaveBeenCalled()
    expect(pulses).toBe(1)
    expect(m.toast).not.toHaveBeenCalled()
  })

  it('does nothing and pulses with Select', () => {
    const down = vi.spyOn(SelectTool.prototype, 'onPointerDown')
    const m = mount('Select')
    hold(m)
    const pulses = pulsesFrom(() => pointer(m, 'pointerdown', CENTER))
    pointer(m, 'pointerup', CENTER)
    expect(down).not.toHaveBeenCalled()
    expect(pulses).toBe(1)
  })

  it('a double click does nothing and pulses', () => {
    const double = vi.spyOn(LineTool.prototype, 'onDoubleClick')
    const m = mount('Line')
    hold(m)
    const pulses = pulsesFrom(() => {
      act(() => {
        fireEvent.dblClick(m.canvas, { clientX: 400, clientY: 300, button: 0 })
      })
    })
    expect(double).not.toHaveBeenCalled()
    expect(pulses).toBeGreaterThanOrEqual(1)
  })

  it('is dropped when the kernel is held and the store has not said so yet (D5)', () => {
    const down = vi.spyOn(LineTool.prototype, 'onPointerDown')
    const m = mount('Line')
    pointer(m, 'pointermove', CENTER, 0, 0)
    holdKernel(m.scene)
    const pulses = pulsesFrom(() => pointer(m, 'pointerdown', CENTER))
    expect(down).not.toHaveBeenCalled()
    expect(pulses).toBe(1)
  })

  it('works again once busy ends', () => {
    const down = vi.spyOn(LineTool.prototype, 'onPointerDown')
    const m = mount('Line')
    hold(m)
    release()
    const pulses = pulsesFrom(() => click(m, CENTER))
    expect(down).toHaveBeenCalledTimes(1)
    expect(pulses).toBe(0)
  })
})

describe('D24: a camera tool while busy keeps its pointer input', () => {
  it.each([
    ['Walk', WalkTool],
    ['Look Around', LookAroundTool],
    ['Position Camera', PositionCameraTool],
  ] as const)('%s takes the press, without a pulse', (name, Class) => {
    const down = vi.spyOn(Class.prototype, 'onPointerDown')
    const m = mount(name)
    hold(m)
    const pulses = pulsesFrom(() => click(m, CENTER))
    expect(down).toHaveBeenCalled()
    expect(pulses).toBe(0)
  })

  it('a Zoom Window drag completes and springs back to Select', () => {
    const m = mount('Zoom Window')
    hold(m)
    const pulses = pulsesFrom(() => {
      pointer(m, 'pointerdown', [200, 200])
      pointer(m, 'pointermove', [500, 450])
      pointer(m, 'pointerup', [500, 450])
    })
    expect(m.reverted).toHaveBeenCalled()
    expect(pulses).toBe(0)
  })

  it.each(['Orbit', 'Pan', 'Zoom'])('%s: a left press does not pulse', (name) => {
    const m = mount(name)
    hold(m)
    expect(pulsesFrom(() => click(m, CENTER))).toBe(0)
  })

  it.each(['Line', 'Orbit'])('OrbitControls still navigates under %s: a middle drag moves the camera', (name) => {
    const m = mount(name)
    hold(m)
    const before = JSON.stringify(m.api().getCamera())
    const pulses = pulsesFrom(() => {
      pointer(m, 'pointerdown', [400, 300], 1)
      pointer(m, 'pointermove', [480, 340], 1)
      pointer(m, 'pointerup', [480, 340], 1)
    })
    expect(m.cameraDrag).toHaveBeenCalledWith(true)
    expect(JSON.stringify(m.api().getCamera())).not.toBe(before)
    expect(pulses).toBe(0)
  })
})

// ------------------------------------------------------------------ D25

describe('D25: the wait cursor', () => {
  const classesOf = (m: Mounted) => [...m.container.classList]

  it('is a class on the viewport container while busy with a model tool, with a rule that beats the inline cursor', () => {
    const m = mount('Line')
    const before = classesOf(m)
    const inline = m.canvas.style.cursor
    hold(m)
    const added = classesOf(m).filter((c) => !before.includes(c))
    expect(added, 'no class was added to the viewport container').not.toHaveLength(0)
    // The tool's own cursor writes are left alone.
    expect(m.canvas.style.cursor).toBe(inline)

    const sheets: string[] = []
    const walk = (dir: string) => {
      for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const path = join(dir, entry.name)
        if (entry.isDirectory()) walk(path)
        else if (entry.name.endsWith('.css')) sheets.push(readFileSync(path, 'utf8').replace(/\/\*[\s\S]*?\*\//g, ''))
      }
    }
    walk(resolve(here, '..'))
    const rules = sheets.flatMap((css) => [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)])
    const rule = rules.find(
      ([, selector, body]) =>
        added.some((c) => selector.includes(`.${c}`)) && /cursor:\s*(wait|progress)\s*!important/.test(body),
    )
    expect(rule, `no "cursor: wait !important" rule for .${added.join(', .')}`).toBeDefined()

    release()
    expect(classesOf(m)).toEqual(before)
  })

  it.each(['Orbit', 'Pan', 'Zoom', 'Zoom Window', 'Walk', 'Look Around', 'Position Camera'])(
    'is not shown with %s',
    (name) => {
      const m = mount(name)
      const before = classesOf(m)
      const inline = m.canvas.style.cursor
      hold(m)
      expect(classesOf(m)).toEqual(before)
      expect(m.canvas.style.cursor).toBe(inline)
    },
  )
})

// ------------------------------------------------------------------ D26

describe('D26: busy beginning cancels the gesture in progress', () => {
  it('a Line drag in progress: a release after the run commits nothing', () => {
    const m = mount('Line')
    pointer(m, 'pointermove', LEFT_OF, 0, 0)
    pointer(m, 'pointerdown', LEFT_OF)
    pointer(m, 'pointermove', RIGHT_OF)
    hold(m)
    expect(m.api().isCapturingInput('5')).toBe(false)
    expect(m.toast).not.toHaveBeenCalled()
    release()
    pointer(m, 'pointerup', RIGHT_OF)
    expect(undoSteps(m)).toBe(0)
  })

  it('a Line drag in progress: a release during the run commits nothing and toasts nothing', () => {
    const m = mount('Line')
    pointer(m, 'pointermove', LEFT_OF, 0, 0)
    pointer(m, 'pointerdown', LEFT_OF)
    pointer(m, 'pointermove', RIGHT_OF)
    hold(m)
    pointer(m, 'pointerup', RIGHT_OF)
    expect(undoSteps(m)).toBe(0)
    expect(m.toast).not.toHaveBeenCalled()
  })

  it('an anchored Line and its typed buffer are dropped', () => {
    const m = anchoredLine()
    key('5')
    expect(lastMeasurement(m)).toContain('5')
    hold(m)
    expect(lastMeasurement(m)).toBe('')
    expect(m.api().isCapturingInput('Enter')).toBe(false)
    release()
    key('Enter')
    expect(undoSteps(m)).toBe(0)
  })

  it('a Select drag-to-move in progress moves nothing', () => {
    const m = mount('Select', (scene) => {
      const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
      const c: Array<[number, number]> = [[-1.5, -1.5], [1.5, -1.5], [1.5, 1.5], [-1.5, 1.5]]
      for (let i = 0; i < 4; i++) {
        const a = c[i]
        const b = c[(i + 1) % 4]
        scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
      }
      scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
    })
    const drag = () => {
      pointer(m, 'pointerdown', CENTER)
      pointer(m, 'pointermove', [480, 340])
    }
    // Control: the same drag commits a move when nothing holds the document.
    const steps = undoSteps(m)
    drag()
    pointer(m, 'pointerup', [480, 340])
    expect(undoSteps(m), 'the control drag did not move the box').toBe(steps + 1)
    m.scene.scene_undo()
    act(() => m.api().refreshScene())

    const after = undoSteps(m)
    drag()
    hold(m)
    release()
    pointer(m, 'pointerup', [480, 340])
    expect(undoSteps(m)).toBe(after)
  })

  it('a camera tool is left alone: a Zoom field-of-view buffer survives and commits', () => {
    const m = mount('Zoom')
    key('3')
    hold(m)
    expect(lastMeasurement(m)).toContain('3')
    key('0')
    expect(lastMeasurement(m)).toContain('30')
    key('Enter')
    expect(m.api().getCamera().fovDeg).toBeCloseTo(30, 3)
  })

  it('a camera tool is not cancelled', () => {
    const cancel = vi.spyOn(WalkTool.prototype, 'cancel')
    const m = mount('Walk')
    cancel.mockClear()
    hold(m)
    expect(cancel).not.toHaveBeenCalled()
  })
})

// ------------------------------------------------------------------ D27 / D45

describe('D27 and D45: keys for a model tool while busy are dropped', () => {
  it.each(['5', '.', 'Enter', 'Escape', 'Backspace', 'ArrowRight', 'ArrowUp'])(
    '%s does not reach the tool, and pulses once',
    (k) => {
      const onKey = vi.spyOn(LineTool.prototype, 'onKey')
      const m = mount('Line')
      hold(m)
      onKey.mockClear()
      m.measurement.mockClear()
      const pulses = pulsesFrom(() => key(k))
      expect(onKey).not.toHaveBeenCalled()
      expect(m.measurement.mock.calls.filter(([text]) => text !== '')).toEqual([])
      expect(pulses).toBe(1)
    },
  )

  it('a typed digit starts no buffer (D45)', () => {
    const m = mount('Line')
    click(m, LEFT_OF)
    hold(m)
    m.measurement.mockClear()
    key('5')
    expect(m.measurement.mock.calls.filter(([text]) => text !== '')).toEqual([])
    release()
    key('Enter')
    expect(undoSteps(m)).toBe(0)
  })

  it.each(['Shift', 'Control', 'Meta', 'Alt'])('a bare %s does not pulse', (k) => {
    const m = mount('Line')
    hold(m)
    const flags = { shiftKey: k === 'Shift', ctrlKey: k === 'Control', metaKey: k === 'Meta', altKey: k === 'Alt' }
    expect(pulsesFrom(() => { key(k, flags); keyUp(k) })).toBe(0)
  })

  it('onShiftKeyDown: Shift does not reach the tool', () => {
    const held = vi.spyOn(LineTool.prototype, 'setShiftHeld')
    const m = mount('Line')
    hold(m)
    held.mockClear()
    key('Shift', { shiftKey: true })
    expect(held).not.toHaveBeenCalledWith(true)
  })

  it('onCtrlKeyDown: a Control tap leaves Scale’s anchor alone', () => {
    const toggle = vi.spyOn(ScaleTool.prototype, 'toggleCenterAnchor')
    const m = mount('Scale')
    hold(m)
    key('Control', { ctrlKey: true })
    keyUp('Control')
    expect(toggle).not.toHaveBeenCalled()
  })

  it('onModeModifierKeyDown: a Control tap leaves Push/Pull’s mode alone', () => {
    const toggle = vi.spyOn(PushPullTool.prototype, 'toggleExtrudeAsNew')
    const m = mount('Push/Pull')
    hold(m)
    key('Control', { ctrlKey: true })
    keyUp('Control')
    expect(toggle).not.toHaveBeenCalled()
  })

  it('onGuideSuppressKeyDown: Control does not reach Tape Measure', () => {
    const suppress = vi.spyOn(TapeMeasureTool.prototype, 'setGuideCreationSuppressed')
    const m = mount('Tape Measure')
    hold(m)
    suppress.mockClear()
    key('Control', { ctrlKey: true })
    expect(suppress).not.toHaveBeenCalledWith(true)
  })

  it('onAltKeyDown: Alt does not turn Paint into the eyedropper', () => {
    const eyedropper = vi.spyOn(PaintTool.prototype, 'setEyedropper')
    const m = mount('Paint')
    hold(m)
    eyedropper.mockClear()
    const inline = m.canvas.style.cursor
    key('Alt', { altKey: true })
    expect(eyedropper).not.toHaveBeenCalledWith(true)
    expect(m.canvas.style.cursor).toBe(inline)
  })

  it('onPrecisionKey: the precision chord does not change snapping', () => {
    const m = mount('Line')
    hold(m)
    m.precision.mockClear()
    key('Alt', { altKey: true, ctrlKey: true })
    expect(m.precision).not.toHaveBeenCalledWith(true)
  })

  it('onRegisteredToolKeyDown: a registered tool’s key hook is not called', (ctx) => {
    requiresPreview(ctx, 'fillet')
    const registration = toolRegistration('Fillet')
    expect(registration?.onKeyDown, 'Fillet has no key hook to watch').toBeDefined()
    const hook = vi.spyOn(registration!, 'onKeyDown' as never)
    const m = mount('Fillet')
    hold(m)
    key('Control', { ctrlKey: true })
    key('Alt', { altKey: true })
    key('7')
    expect(hook).not.toHaveBeenCalled()
  })

  it('onPreciseModifierKeyDown: Control still holds the precise orbit, a camera-only key', () => {
    const m = mount('Line')
    hold(m)
    vi.mocked(setPreciseOrbit).mockClear()
    const pulses = pulsesFrom(() => key('Control', { ctrlKey: true }))
    expect(setPreciseOrbit).toHaveBeenCalledWith(expect.anything(), true)
    expect(pulses).toBe(0)
    keyUp('Control')
  })
})

describe('D27: with a camera tool, keys are handled as today', () => {
  it('Zoom field-of-view entry works', () => {
    const m = mount('Zoom')
    hold(m)
    const pulses = pulsesFrom(() => {
      key('3')
      key('0')
      key('Backspace')
      key('5')
      key('Enter')
    })
    expect(m.api().getCamera().fovDeg).toBeCloseTo(35, 3)
    expect(pulses).toBe(0)
  })

  it('Walk eye-height entry takes its digits', () => {
    const onKey = vi.spyOn(WalkTool.prototype, 'onKey')
    const m = mount('Walk')
    hold(m)
    onKey.mockClear()
    const pulses = pulsesFrom(() => {
      key('2')
    })
    expect(onKey).toHaveBeenCalled()
    expect(lastMeasurement(m)).toContain('2')
    expect(pulses).toBe(0)
  })
})

// ------------------------------------------------------------------ D27: plugin-forwarded keys

describe('D27: a key a plugin frame forwards while busy', () => {
  const press = (k: string): ForwardedKey => ({
    key: k,
    code: `Key${k.toUpperCase()}`,
    keyCode: k.toUpperCase().charCodeAt(0),
    alt: false,
    ctrl: false,
    meta: false,
    shift: false,
    repeat: false,
    isComposing: false,
  })

  const forward = (k: string) => {
    const run = vi.fn()
    renderHook(() => useKeymapDispatch({ isMac: false, nativeMenu: false, run }))
    abortHold = holdKernel(new Scene())
    setStore()
    let ran: string | null = null
    const pulses = pulsesFrom(() => {
      ran = dispatchForwardedKey(press(k), { allowHistory: true })
    })
    release()
    return { run, ran, pulses }
  }

  it('runs a camera command', () => {
    const { run, pulses } = forward('o')
    expect(run).toHaveBeenCalledWith('tool-orbit')
    expect(pulses).toBe(0)
  })

  it('drops a model tool command and pulses', () => {
    const { run, ran, pulses } = forward('l')
    expect(run).not.toHaveBeenCalled()
    expect(ran).toBeNull()
    expect(pulses).toBe(1)
  })
})
