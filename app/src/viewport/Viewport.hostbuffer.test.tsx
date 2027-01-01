/**
 * The host's typed-value buffer (docs/design/lost-actions.md D44, D45, D33,
 * D34). A typed-entry key no tool takes starts a buffer in the Viewport and
 * shows it blocked with `TypedValueUnused`.
 *
 * Mounts the REAL `Viewport` over the REAL compiled kernel, with the REAL
 * keymap dispatcher wired the way App wires it (`toolCapturesKey` asks
 * `isCapturingInput`), so "a bare 5 switches tool" is observed as the
 * command the keymap runs.
 */

import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { setBusy } from '../api/busyState'
import { useKeymapDispatch } from '../keymap/useKeymap'
import { ShellTool } from '../tools/ShellTool'
import { SliceTool } from '../tools/SliceTool'
import { LoftTool } from '../tools/LoftTool'
import { DimensionTool } from '../tools/DimensionTool'
import { WalkTool } from '../tools/WalkTool'
import { LookAroundTool } from '../tools/LookAroundTool'
import { PositionCameraTool } from '../tools/PositionCameraTool'
import { SectionPlaneTool } from '../tools/SectionPlaneTool'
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


beforeEach(() => setBusy(null))
afterEach(() => {
  setBusy(null)
  vi.restoreAllMocks()
  for (const el of document.querySelectorAll('[data-test-owner]')) el.remove()
})

// ------------------------------------------------------------------ harness

interface Mounted {
  canvas: HTMLCanvasElement
  scene: Scene
  api: () => ViewportApi
  measurement: ReturnType<typeof vi.fn>
  toast: ReturnType<typeof vi.fn>
  /** Command ids the keymap ran. */
  ran: string[]
  switchTool: (tool: string) => void
}

let seq = 0

function mount(tool: string): Mounted {
  const scene = new Scene()
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  const measurement = vi.fn()
  const toast = vi.fn()
  const ran: string[] = []
  function Host({ active, n }: { active: string; n: number }) {
    useKeymapDispatch({
      isMac: false,
      nativeMenu: false,
      run: (id) => { ran.push(id) },
      toolCapturesKey: (k) => apiRef.current?.isCapturingInput?.(k) ?? false,
    })
    return (
      <Viewport
        wasmScene={scene as unknown as WasmScene}
        apiRef={apiRef}
        onMeasurement={measurement}
        onToast={toast}
        activeTool={active}
        activeToolSeq={n}
      />
    )
  }
  const view = render(<Host active="Select" n={++seq} />)
  const switchTool = (t: string) => view.rerender(<Host active={t} n={++seq} />)
  if (tool !== 'Select') switchTool(tool)
  const canvas = view.container.querySelector('canvas')
  if (canvas === null || apiRef.current === null) throw new Error('the viewport did not mount')
  return { canvas, scene, api: () => apiRef.current!, measurement, toast, ran, switchTool }
}

type At = [number, number]
const CENTER: At = [400, 300]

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

type Shown = { text: string | undefined; blocked: { code: string; reason: string } | undefined }
const shown = (m: Mounted): Shown => {
  const call = m.measurement.mock.calls.at(-1)
  return {
    text: call?.[0] as string | undefined,
    blocked: (call?.[1] as { blocked?: { code: string; reason: string } } | undefined)?.blocked,
  }
}
const text = (m: Mounted): string | undefined => shown(m).text
const blocked = (m: Mounted) => shown(m).blocked
/** Any measurement call at all that carried TypedValueUnused. */
const everBlockedUnused = (m: Mounted): boolean =>
  m.measurement.mock.calls.some((c) => (c[1] as { blocked?: { code: string } } | undefined)?.blocked?.code === 'TypedValueUnused')

const unused = (tool: string) => ({ code: 'TypedValueUnused', reason: `${tool} has no value to type right now.` })

const TOOLS = ['Select', 'Eraser', 'Paint'] as const

// ------------------------------------------------------------------ D44

describe.each(TOOLS)('%s, nothing in progress', (tool) => {
  it('a typed 7 shows the box red with TypedValueUnused and the per-tool message', () => {
    const m = mount(tool)
    key('7')
    expect(text(m)).toBe('7')
    expect(blocked(m)).toEqual(unused(tool))
    expect(m.toast).not.toHaveBeenCalled()
  })

  it('a 5 after it joins the buffer; it is not a tool switch', () => {
    const m = mount(tool)
    key('7')
    expect(m.api().isCapturingInput('5')).toBe(true)
    key('5')
    expect(text(m)).toBe('75')
    expect(blocked(m)).toEqual(unused(tool))
    expect(m.ran).toEqual([])
  })

  it('digits 1 to 6 all join', () => {
    const m = mount(tool)
    key('7')
    for (const k of ['1', '2', '3', '4', '5', '6']) expect(m.api().isCapturingInput(k), k).toBe(true)
    key('1', '2', '3', '4', '5', '6')
    expect(text(m)).toBe('7123456')
    expect(m.ran).toEqual([])
  })

  it('a leading minus or point opens the buffer too', () => {
    const m = mount(tool)
    key('-')
    expect(text(m)).toBe('-')
    expect(blocked(m)).toEqual(unused(tool))
    key('Escape')
    key('.')
    expect(text(m)).toBe('.')
    expect(blocked(m)).toEqual(unused(tool))
  })

  it('Backspace edits it and an empty value hides the box', () => {
    const m = mount(tool)
    key('7', '5', 'Backspace')
    expect(text(m)).toBe('7')
    expect(blocked(m)).toEqual(unused(tool))
    key('Backspace')
    expect(text(m)).toBe('')
    expect(blocked(m)).toBeUndefined()
    expect(m.api().isCapturingInput('Backspace')).toBe(false)
  })

  it('Enter does nothing: no toast, no write, the value stays', () => {
    const m = mount(tool)
    const depth = m.scene.history_memory().undo_steps()
    key('7', '5')
    m.measurement.mockClear()
    expect(m.api().isCapturingInput('Enter')).toBe(true)
    key('Enter')
    expect(m.toast).not.toHaveBeenCalled()
    expect(m.ran).toEqual([])
    expect(m.scene.history_memory().undo_steps()).toBe(depth)
    // Either nothing was reported or the same blocked value was.
    if (m.measurement.mock.calls.length > 0) {
      expect(text(m)).toBe('75')
      expect(blocked(m)).toEqual(unused(tool))
    }
    key('Backspace')
    expect(text(m)).toBe('7')
  })

  it.each([
    ['Escape', (_m: Mounted) => key('Escape')],
    ['a pointer press', (m: Mounted) => click(m, CENTER)],
    ['a tool switch', (m: Mounted) => act(() => m.switchTool(tool === 'Select' ? 'Eraser' : 'Select'))],
  ])('%s clears it', (_name, run) => {
    const m = mount(tool)
    key('7', '5')
    expect(blocked(m)).toEqual(unused(tool))
    run(m)
    expect(text(m)).toBe('')
    expect(blocked(m)).toBeUndefined()
    expect(m.api().isCapturingInput('5')).toBe(false)
    expect(m.api().isCapturingInput('Escape')).toBe(false)
  })

  it('a bare 5 with an empty buffer switches tool as today', () => {
    const m = mount(tool)
    expect(m.api().isCapturingInput('5')).toBe(false)
    key('5')
    expect(m.ran).toEqual(['tool-rotate'])
    expect(everBlockedUnused(m)).toBe(false)
    expect(text(m) ?? '').toBe('')
  })

  it('after the buffer is cleared, a bare 5 switches tool again', () => {
    const m = mount(tool)
    key('7', 'Escape', '5')
    expect(m.ran).toEqual(['tool-rotate'])
  })
})

describe('isCapturingInput and the keymap ask', () => {
  it('captures Backspace, Enter, Escape and typed-entry keys only while the host buffer is non-empty', () => {
    const m = mount('Select')
    const keys = ['0', '5', '9', '-', '.', 'Backspace', 'Enter', 'Escape']
    for (const k of keys) expect(m.api().isCapturingInput(k), `empty ${k}`).toBe(false)
    key('7')
    for (const k of keys) expect(m.api().isCapturingInput(k), `buffered ${k}`).toBe(true)
    // Anything else keeps its meaning, a keymap-bound letter included.
    for (const k of ['e', 'r', 'b', 'Tab']) expect(m.api().isCapturingInput(k), `buffered ${k}`).toBe(false)
    key('Escape')
    for (const k of keys) expect(m.api().isCapturingInput(k), `cleared ${k}`).toBe(false)
  })

  it('a key the keymap binds, which is not typed entry, is untouched', () => {
    const m = mount('Select')
    key('e')
    expect(m.ran).toEqual(['tool-eraser'])
    expect(everBlockedUnused(m)).toBe(false)
    key('7')
    expect(blocked(m)?.code).toBe('TypedValueUnused')
    // With a buffer showing, a bound letter still runs its command.
    key('b')
    expect(m.ran).toEqual(['tool-eraser', 'tool-paint'])
  })

  it('a key with a modifier is not typed entry', () => {
    const m = mount('Select')
    fireEvent.keyDown(document.body, { key: '7', ctrlKey: true })
    fireEvent.keyDown(document.body, { key: '7', metaKey: true })
    expect(everBlockedUnused(m)).toBe(false)
  })
})

describe('a focused field or an open dialog', () => {
  it('a focused text field is untouched, and so is a buffer already showing', () => {
    const m = mount('Select')
    const input = document.createElement('input')
    input.setAttribute('data-test-owner', '')
    document.body.appendChild(input)
    input.focus()
    fireEvent.keyDown(input, { key: '7' })
    fireEvent.keyDown(input, { key: '5' })
    expect(everBlockedUnused(m)).toBe(false)
    expect(m.api().isCapturingInput('5')).toBe(false)
    // A buffer started on the canvas is not edited from the field.
    key('8')
    expect(text(m)).toBe('8')
    fireEvent.keyDown(input, { key: '9' })
    fireEvent.keyDown(input, { key: 'Backspace' })
    expect(text(m)).toBe('8')
  })

  it('an open dialog is untouched', () => {
    const m = mount('Eraser')
    const sheet = document.createElement('div')
    sheet.setAttribute('role', 'dialog')
    sheet.setAttribute('aria-modal', 'true')
    sheet.setAttribute('data-test-owner', '')
    document.body.appendChild(sheet)
    key('7', '5')
    expect(everBlockedUnused(m)).toBe(false)
    expect(m.ran).toEqual([])
  })

  it('a non-blocking floating window (aria-modal=false) does not own the keyboard', () => {
    const m = mount('Eraser')
    const sheet = document.createElement('div')
    sheet.setAttribute('role', 'dialog')
    sheet.setAttribute('aria-modal', 'false')
    sheet.setAttribute('data-test-owner', '')
    document.body.appendChild(sheet)
    key('7')
    expect(blocked(m)).toEqual(unused('Eraser'))
  })
})

describe('tools with their own buffer', () => {
  // Shell and Loft are Preview tools; the rows are named after the tool.
  beforeEach((ctx) => {
    if (ctx.task.name.startsWith('Shell:')) requiresPreview(ctx, 'shell')
    if (ctx.task.name.startsWith('Loft:')) requiresPreview(ctx, 'loft')
  })

  it('Slice, idle, takes the digit itself; no host buffer', () => {
    const m = mount('Slice')
    expect(m.api().isCapturingInput('7')).toBe(true)
    key('7')
    expect(everBlockedUnused(m)).toBe(false)
  })

  // The tools below take a typed value only in some stage. Whatever stage that
  // is, D44 must not fire while the tool's own `capturesKey` (or
  // `capturingInput`) says it captures: force that answer on the prototype.
  it.each([
    ['Shell', ShellTool.prototype, 'capturesKey'],
    ['Loft', LoftTool.prototype, 'capturesKey'],
    ['Dimension', DimensionTool.prototype, 'capturingInput'],
    ['Walk', WalkTool.prototype, 'capturesKey'],
    ['Look Around', LookAroundTool.prototype, 'capturesKey'],
    ['Position Camera', PositionCameraTool.prototype, 'capturesKey'],
    ['Section Plane', SectionPlaneTool.prototype, 'capturesKey'],
    ['Slice', SliceTool.prototype, 'capturesKey'],
  ] as const)('%s: a key the tool captures never starts a host buffer', (tool, proto, method) => {
    vi.spyOn(proto as unknown as Record<string, () => boolean>, method as string).mockReturnValue(true)
    const m = mount(tool)
    key('7', '5')
    expect(everBlockedUnused(m), tool).toBe(false)
    expect(m.ran, tool).toEqual([])
  })

  it.each(['Orbit', 'Pan', 'Zoom', 'Walk', 'Look Around', 'Position Camera'])('camera tool %s is untouched', (tool) => {
    const m = mount(tool)
    key('7', '5', 'Backspace', 'Enter')
    expect(everBlockedUnused(m), tool).toBe(false)
  })
})

// ------------------------------------------------------------------ D45

describe('while a plugin command holds the document', () => {
  const HOLD = { plugin: 'dev.hold', pluginName: 'Hold', label: 'Holding', startedAt: 0, cancel: () => {} }

  it.each(TOOLS)('%s buffers no typed entry', (tool) => {
    const m = mount(tool)
    act(() => setBusy(HOLD))
    key('7', '5')
    expect(everBlockedUnused(m)).toBe(false)
    expect(text(m) ?? '').toBe('')
    expect(m.api().isCapturingInput('5')).toBe(false)
  })

  it('a buffer on screen when busy begins is cleared', () => {
    const m = mount('Select')
    key('7', '5')
    expect(text(m)).toBe('75')
    act(() => setBusy(HOLD))
    expect(text(m)).toBe('')
    expect(blocked(m)).toBeUndefined()
    expect(m.api().isCapturingInput('5')).toBe(false)
    expect(m.api().isCapturingInput('Backspace')).toBe(false)
  })

  it('and none starts after the hold ends until a key is typed again', () => {
    const m = mount('Select')
    key('7')
    act(() => setBusy(HOLD))
    act(() => setBusy(null))
    expect(text(m)).toBe('')
    key('8')
    expect(text(m)).toBe('8')
    expect(blocked(m)).toEqual(unused('Select'))
  })
})

describe('typing after a refused value', () => {
  it.each(['Look Around', 'Zoom'])('%s: the next digit replaces it', (tool) => {
    const m = mount(tool)
    key('1', '.', '.', 'Enter')
    expect(text(m)).toContain('1..')
    key('3')
    expect(text(m)).toContain('3')
    expect(text(m)).not.toContain('.')
    key('5')
    expect(text(m)).toContain('35')
  })

  it('Backspace still removes one character, and what follows is appended', () => {
    const m = mount('Look Around')
    key('1', '2', '.', '.', 'Enter', 'Backspace', '3')
    expect(text(m)).toContain('12.3')
  })
})
