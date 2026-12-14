/**
 * A Push/Pull window that ended, end to end (docs/design/lost-actions.md D32
 * to D39, D43).
 *
 * Mounts the REAL `Viewport` over the REAL compiled kernel (the harness of
 * Viewport.busy.test.tsx). The Viewport's `onDocumentChanged` is wired back
 * into `documentChanged()`, as App wires it.
 */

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
  vi.restoreAllMocks()
})

// ------------------------------------------------------------------ harness

interface Mounted {
  scene: Scene
  canvas: HTMLCanvasElement
  api: () => ViewportApi
  measurement: ReturnType<typeof vi.fn>
  toast: ReturnType<typeof vi.fn>
  switchTool: (tool: string) => void
}

let seq = 0

function box(scene: Scene): void {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[-1.5, -1.5], [1.5, -1.5], [1.5, 1.5], [-1.5, 1.5]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

function mount(): Mounted {
  const scene = new Scene()
  box(scene)
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  const measurement = vi.fn()
  const toast = vi.fn()
  const props = {
    wasmScene: scene as unknown as WasmScene,
    apiRef,
    onMeasurement: measurement,
    onToast: toast,
    // App.handleDocumentChanged's half of D37 (b).
    onDocumentChanged: () => {
      ;(apiRef.current as { documentChanged?: () => void } | null)?.documentChanged?.()
    },
  }
  const view = render(<Viewport {...props} activeTool="Select" activeToolSeq={++seq} />)
  const switchTool = (tool: string) => {
    view.rerender(<Viewport {...props} activeTool={tool} activeToolSeq={++seq} />)
  }
  switchTool('Push/Pull')
  const canvas = view.container.querySelector('canvas')
  if (canvas === null || apiRef.current === null) throw new Error('the viewport did not mount')
  return { scene, canvas, api: () => apiRef.current!, measurement, toast, switchTool }
}

type At = [number, number]
const CENTER: At = [400, 300]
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

function key(...keys: string[]): void {
  for (const k of keys) fireEvent.keyDown(document.body, { key: k })
}

const text = (m: Mounted): string | undefined => m.measurement.mock.calls.at(-1)?.[0] as string | undefined
const blocked = (m: Mounted) =>
  (m.measurement.mock.calls.at(-1)?.[1] as { blocked?: { code: string; reason: string } } | undefined)?.blocked
const steps = (m: Mounted): number => m.scene.history_memory().undo_steps()
const heights = (m: Mounted): number[] =>
  [...m.scene.object_ids()].map((id) => Math.round(m.scene.object_bounds(id)[5] * 1000) / 1000)

const ENDED = { code: 'RetypeEnded', reason: 'Push/Pull already finished. Click to start again.' }
const ZERO = { code: 'TypedZeroDistance', reason: 'Type a distance other than 0.' }

/** Push/Pulls the face under the centre by a typed 0.5: the retype window is
 *  open on it. */
function pushed(): Mounted {
  const m = mount()
  click(m, CENTER)
  key('0', '.', '5', 'Enter')
  expect(m.toast).not.toHaveBeenCalled()
  expect(heights(m)).toEqual([1.5])
  m.measurement.mockClear()
  return m
}

/** A write nobody in the tool made. */
function foreignWrite(m: Mounted): void {
  const before = m.scene.history_generation()
  m.scene.add_guide_point(5, 5, 0)
  expect(m.scene.history_generation()).not.toBe(before)
}

// ------------------------------------------------------------------ controls

describe('the harness', () => {
  it('a typed distance after the commit retypes it', () => {
    const m = pushed()
    key('2', 'Enter')
    expect(heights(m)).toEqual([3])
    expect(m.toast).not.toHaveBeenCalled()
  })
})

// ------------------------------------------------------------------ D36 to D39

describe('a window ended by another change', () => {
  it('documentChanged ends it with no key and the box clears; then typed keys show blocked', () => {
    const m = pushed()
    key('5')
    expect(text(m)).toContain('5')
    foreignWrite(m)
    act(() => m.api().documentChanged())
    expect(text(m)).toBe('')
    const height = heights(m)
    const depth = steps(m)
    key('5', '0')
    expect(text(m)).toContain('50')
    expect(blocked(m)).toEqual(ENDED)
    key('Enter')
    expect(blocked(m)).toEqual(ENDED)
    expect(heights(m)).toEqual(height)
    expect(steps(m)).toBe(depth)
    expect(m.toast).not.toHaveBeenCalled()
  })

  it('is found at the key when nothing said the document changed', () => {
    const m = pushed()
    foreignWrite(m)
    key('7')
    expect(text(m)).toContain('7')
    expect(blocked(m)).toEqual(ENDED)
    key('Enter')
    expect(heights(m)).toEqual([1.5])
    expect(m.toast).not.toHaveBeenCalled()
  })

  it.each([
    ['Undo', (m: Mounted) => act(() => { m.api().runUndo() })],
    ['Undo then Redo', (m: Mounted) => act(() => { m.api().runUndo(); m.api().runRedo() })],
    ['a host delete', (m: Mounted) => {
      const guide = m.scene.add_guide_point(5, 5, 0)
      act(() => { m.api().runDelete([], [guide]) })
    }],
  ])('%s ends it; typed keys show blocked', (_name, run) => {
    const m = pushed()
    key('3')
    run(m)
    expect(text(m)).toBe('')
    const height = heights(m)
    key('2', '0')
    expect(text(m)).toContain('20')
    expect(blocked(m)).toEqual(ENDED)
    key('Enter')
    expect(heights(m)).toEqual(height)
    expect(m.toast).not.toHaveBeenCalled()
  })

  it('digits 1 to 6 are captured, so they are not tool switches', () => {
    const m = pushed()
    foreignWrite(m)
    for (const k of ['1', '2', '3', '4', '5', '6']) expect(m.api().isCapturingInput(k), k).toBe(true)
    key('1', '2', '3', '4', '5', '6')
    expect(text(m)).toContain('123456')
    expect(blocked(m)).toEqual(ENDED)
  })

  it('Backspace edits and an empty value hides', () => {
    const m = pushed()
    foreignWrite(m)
    key('5', '0', 'Backspace')
    expect(text(m)).not.toContain('50')
    expect(blocked(m)).toEqual(ENDED)
    key('Backspace')
    expect(text(m)).toBe('')
    expect(blocked(m)).toBeUndefined()
  })

  it.each([
    ['Escape', (_m: Mounted) => key('Escape')],
    ['a pointer press', (m: Mounted) => click(m, AWAY)],
    ['a tool switch', (m: Mounted) => act(() => m.switchTool('Select'))],
  ])('%s clears it', (_name, run) => {
    const m = pushed()
    foreignWrite(m)
    key('5', '0')
    expect(blocked(m)).toEqual(ENDED)
    run(m)
    expect(text(m)).toBe('')
    expect(blocked(m)).toBeUndefined()
    expect(m.api().isCapturingInput('5')).toBe(false)
  })
})

describe('a window that does not end', () => {
  it("the tool's own commit and retypes", () => {
    const m = pushed()
    key('2', 'Enter')
    key('1', 'Enter')
    expect(heights(m)).toEqual([2])
    expect(blocked(m)).toBeUndefined()
    expect(m.api().isCapturingInput('4')).toBe(true)
    expect(m.toast).not.toHaveBeenCalled()
  })

  it('a change that is not undoable (D40)', () => {
    const m = pushed()
    const before = m.scene.history_generation()
    m.scene.set_hidden(new BigUint64Array(), new BigUint64Array())
    expect(m.scene.history_generation()).toBe(before)
    act(() => m.api().documentChanged())
    key('2', 'Enter')
    expect(heights(m)).toEqual([3])
    expect(m.toast).not.toHaveBeenCalled()
  })

  it('a plugin command that wrote and was then cancelled (D40)', () => {
    const m = pushed()
    const PLUGIN = 'dev.hold'
    m.scene.register_plugin_commands(
      PLUGIN,
      JSON.stringify([{ id: 'hold', class: 'mutating', summary: 'Holds the document.', label: 'Holding', permission: 'model.write' }]),
    )
    const conn = m.scene.api_plugin_connection_open(
      JSON.stringify({ ceiling: 'app', permissions: ['model.write'], plugin: PLUGIN, app: null, document: null }),
    )
    const dispatch = (id: number, method: string, params: unknown): { pending?: { token?: number }; error?: unknown } =>
      JSON.parse(m.scene.api_dispatch(conn, JSON.stringify({ jsonrpc: '2.0', id, method, params })) ?? '{}')
    dispatch(0, 'hew.meta.hello', { protocol: 1 })
    dispatch(1, 'hew.doc.attach', {})
    const forward = dispatch(2, `${PLUGIN}.hold`, {}).pending?.token
    expect(forward).toBeDefined()
    const token = m.scene.compound_begin(conn, BigInt(forward!))
    const wrote = dispatch(3, 'hew.guide.point', { point: [5, 5, 0] })
    expect(wrote.error).toBeUndefined()
    m.scene.compound_abort(token)
    act(() => m.api().documentChanged())
    key('2', 'Enter')
    expect(heights(m)).toEqual([3])
    expect(m.toast).not.toHaveBeenCalled()
  })
})

// ------------------------------------------------------------------ D43

describe('a typed zero', () => {
  it('during the drag: blocked at Enter, then finished to 0.5 and applied', () => {
    const m = mount()
    click(m, CENTER)
    key('0', 'Enter')
    expect(blocked(m)).toEqual(ZERO)
    expect(m.toast).not.toHaveBeenCalled()
    key('.', '5')
    expect(blocked(m)).toBeUndefined()
    key('Enter')
    expect(heights(m)).toEqual([1.5])
    expect(m.toast).not.toHaveBeenCalled()
  })

  it('during the drag: blocked after the pause, not before', () => {
    const m = mount()
    click(m, CENTER)
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    key('0')
    act(() => { vi.advanceTimersByTime(499) })
    expect(blocked(m)).toBeUndefined()
    act(() => { vi.advanceTimersByTime(1) })
    expect(blocked(m)).toEqual(ZERO)
    key('Escape')
    expect(text(m)).toBe('')
    expect(heights(m)).toEqual([1])
  })

  it('in the retype window: blocked, no toast, and the window still retypes', () => {
    const m = pushed()
    key('0', 'Enter')
    expect(blocked(m)).toEqual(ZERO)
    expect(heights(m)).toEqual([1.5])
    expect(m.toast).not.toHaveBeenCalled()
    key('Backspace', '2', 'Enter')
    expect(heights(m)).toEqual([3])
  })
})
