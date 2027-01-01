/**
 * The decimal mark setting, end to end through `Viewport`'s `onKeyDown`
 * (docs/design/decimal-mark.md decisions 4 to 8, 16 and 17).
 *
 * Mounts the REAL `Viewport` over the REAL compiled kernel with the REAL
 * keymap dispatcher (the harness of Viewport.hostbuffer.test.tsx) and
 * dispatches real `KeyboardEvent`s. Everything is asserted on what can be
 * seen: the Measurements box text and blocked reason, toasts, the geometry.
 */

import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import { useKeymapDispatch } from '../keymap/useKeymap'
import { setDecimalMarkSetting } from '../settings/decimalMark'
import { setLengthUnit } from '../settings/units'
import { WalkTool } from '../tools/WalkTool'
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
  setLengthUnit('m')
  setDecimalMarkSetting('period')
})
afterEach(() => {
  setDecimalMarkSetting('auto')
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
}

let seq = 0

/** Mounts on Select and switches to `tool`. With `box`, the scene holds a
 *  3 x 3 x 1 m box around the origin. */
function mount(tool: string, box = false): Mounted {
  const scene = new Scene()
  if (box) addBox(scene)
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  const measurement = vi.fn()
  const toast = vi.fn()
  const ran: string[] = []
  function Host({ active, n }: { active: string; n: number }) {
    useKeymapDispatch({
      isMac: false,
      nativeMenu: false,
      run: (id) => { ran.push(id) },
      // Whatever the dispatcher asks with (key, code, Shift) is passed on.
      toolCapturesKey: (...asked: [string]) => apiRef.current?.isCapturingInput?.(...asked) ?? false,
    })
    return (
      <Viewport
        wasmScene={scene as unknown as WasmScene}
        apiRef={apiRef}
        onMeasurement={measurement}
        onToast={toast}
        onDocumentChanged={() => {
          ;(apiRef.current as { documentChanged?: () => void } | null)?.documentChanged?.()
        }}
        activeTool={active}
        activeToolSeq={n}
      />
    )
  }
  const view = render(<Host active="Select" n={++seq} />)
  if (tool !== 'Select') view.rerender(<Host active={tool} n={++seq} />)
  const canvas = view.container.querySelector('canvas')
  if (canvas === null || apiRef.current === null) throw new Error('the viewport did not mount')
  return { canvas, scene, api: () => apiRef.current!, measurement, toast, ran }
}

function addBox(scene: Scene): void {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[-1.5, -1.5], [1.5, -1.5], [1.5, 1.5], [-1.5, 1.5]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

type At = [number, number]
const CENTER: At = [400, 300]
const AIM: At = [520, 360]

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

/** Each character as its own keydown; a longer name ("Enter") as one. */
function type(text: string): void {
  const named = /^(Enter|Escape|Backspace|Shift)$/.test(text)
  for (const k of named ? [text] : [...text]) fireEvent.keyDown(document.body, { key: k })
}

/** One keydown with its physical key and modifiers. False when the app called
 *  `preventDefault` on it. */
function press(init: KeyboardEventInit, target: Element = document.body): boolean {
  return fireEvent.keyDown(target, init)
}

/** The keypad decimal key of a comma layout, NumLock on. */
const KEYPAD_COMMA: KeyboardEventInit = { key: ',', code: 'NumpadDecimal' }

type Blocked = { code: string; reason: string }
const text = (m: Mounted): string => (m.measurement.mock.calls.at(-1)?.[0] as string | undefined) ?? ''
const blocked = (m: Mounted): Blocked | undefined =>
  (m.measurement.mock.calls.at(-1)?.[1] as { blocked?: Blocked } | undefined)?.blocked

const cantRead = (shown: string): Blocked => ({ code: 'TypedValueUnused', reason: `Can't read “${shown}”.` })
const noValue = (tool: string): Blocked => ({ code: 'TypedValueUnused', reason: `${tool} has no value to type right now.` })

/** `isCapturingInput` with the physical key and Shift (decision 4). */
const captures = (m: Mounted, key: string, code: string, shiftKey = false): boolean =>
  (m.api().isCapturingInput as (key: string, code: string, shiftKey: boolean) => boolean)(key, code, shiftKey)

/** Every sketch segment, as [length, x extent ends, y extent ends]. */
function segments(m: Mounted): number[][] {
  const out: number[][] = []
  for (const s of m.scene.sketch_ids()) {
    const p = [...m.scene.sketch_lines(s)]
    for (let i = 0; i + 5 < p.length; i += 6) out.push(p.slice(i, i + 6))
  }
  return out
}
const round = (v: number): number => Math.round(v * 1000) / 1000
const lengths = (m: Mounted): number[] =>
  segments(m).map(([ax, ay, az, bx, by, bz]) => round(Math.hypot(bx - ax, by - ay, bz - az)))
/** The two side lengths of the one rectangle drawn, smaller first. */
function sides(m: Mounted): number[] {
  const all = lengths(m)
  expect(all).toHaveLength(4)
  all.sort((a, b) => a - b)
  return [all[0], all[3]]
}
const height = (m: Mounted): number => round(m.scene.object_bounds([...m.scene.object_ids()][0])[5])

/** A tool with its first point placed and the cursor aiming away from it. */
function anchored(tool: 'Line' | 'Rectangle'): Mounted {
  const m = mount(tool)
  click(m, CENTER)
  pointer(m, 'pointermove', AIM, 0)
  return m
}

/** Line, first point down, Shift holding the direction. */
function locked(): Mounted {
  const m = anchored('Line')
  press({ key: 'Shift', code: 'ShiftLeft', shiftKey: true })
  return m
}

// ------------------------------------------------------------------ the harness

describe('the harness', () => {
  it('a typed length draws that segment', () => {
    const line = anchored('Line')
    type('2.5')
    type('Enter')
    expect(lengths(line)).toEqual([2.5])
  })

  it('a typed pair draws that rectangle', () => {
    const m = anchored('Rectangle')
    type('3,4')
    type('Enter')
    expect(sides(m)).toEqual([3, 4])
  })
})

// ------------------------------------------------------------------ point 1: field of view

describe('field of view entry', () => {
  it.each([',', '.'])('Comma: a typed "%s" is the mark, shown as a comma', (mark) => {
    setDecimalMarkSetting('comma')
    const m = mount('Zoom')
    type(`37${mark}5`)
    expect(text(m)).toBe('37,5')
    expect(blocked(m)).toBeUndefined()
  })

  it('Period: the keypad key of a comma layout is a period', () => {
    const m = mount('Zoom')
    type('37')
    press(KEYPAD_COMMA)
    expect(text(m)).toBe('37.')
  })

  it('Comma: "2;5" is red at the ";" and Enter keeps it, with no toast', () => {
    setDecimalMarkSetting('comma')
    const m = mount('Zoom')
    type('2;')
    expect(blocked(m)).toEqual(cantRead('2;'))
    type('5')
    type('Enter')
    expect(text(m)).toBe('2;5')
    expect(blocked(m)).toEqual(cantRead('2;5'))
    expect(m.toast).not.toHaveBeenCalled()
  })

  it('Period: two marks are red on the keystroke; Backspace clears it', () => {
    const m = mount('Zoom')
    type('1,0')
    expect(blocked(m)).toBeUndefined()
    type('.')
    expect(blocked(m)).toEqual(cantRead('1,0.'))
    type('Backspace')
    expect(blocked(m)).toBeUndefined()
  })
})

// ------------------------------------------------------------------ points 2 and 4: host buffer

describe('host buffer (nothing takes the key)', () => {
  it.each([
    ['period', '7;', '7,'],
    ['period', '7,', '7,'],
    ['comma', '7;', '7;'],
    ['comma', '7,', '7,'],
    ['comma', '7.', '7,'],
  ] as const)('%s: typing %s shows %s', (setting, typed, shown) => {
    setDecimalMarkSetting(setting)
    const m = mount('Select')
    type(typed)
    expect(text(m)).toBe(shown)
    expect(blocked(m)).toEqual(noValue('Select'))
  })

  it.each([
    ['period', '.'],
    ['comma', ','],
  ] as const)('%s: the keypad key adds "%s" to a buffer, and starts one', (setting, shown) => {
    setDecimalMarkSetting(setting)
    const m = mount('Select')
    press(KEYPAD_COMMA)
    expect(text(m)).toBe(shown)
    type('Escape')
    type('7')
    press({ key: '.', code: 'NumpadComma' })
    expect(text(m)).toBe(`7${shown}`)
  })

  it('the keypad key with NumLock off is left alone', () => {
    const m = mount('Select')
    type('7')
    press({ key: 'Delete', code: 'NumpadDecimal' })
    expect(text(m)).toBe('7')
  })

  it.each([['period', ','], ['comma', ';']] as const)('%s: a first ";" starts a buffer showing "%s"', (setting, shown) => {
    setDecimalMarkSetting(setting)
    const m = mount('Select')
    expect(press({ key: ';', code: 'Semicolon' })).toBe(false)
    expect(text(m)).toBe(shown)
  })

  it('isCapturingInput answers for the translated key', () => {
    const m = mount('Select')
    expect(captures(m, ';', 'Semicolon')).toBe(false)
    type('7')
    expect(captures(m, ';', 'Semicolon')).toBe(true)
  })

  it.each(['ctrlKey', 'metaKey', 'altKey'] as const)('";" with %s is not typed entry', (mod) => {
    const m = mount('Select')
    type('7')
    expect(press({ key: ';', code: 'Semicolon', [mod]: true })).toBe(true)
    expect(text(m)).toBe('7')
  })
})

// ------------------------------------------------------------------ point 3: capturing branch

describe('a tool mid-entry', () => {
  it('Comma: a typed comma is the mark and commits', () => {
    setDecimalMarkSetting('comma')
    const m = anchored('Line')
    type('2,5')
    expect(text(m)).toContain('2,5')
    type('Enter')
    expect(lengths(m)).toEqual([2.5])
  })

  it('Comma: a typed period shows as a comma', () => {
    setDecimalMarkSetting('comma')
    const m = anchored('Line')
    type('2.5')
    expect(text(m)).toContain('2,5')
    type('Enter')
    expect(lengths(m)).toEqual([2.5])
  })

  it.each([['period', '.'], ['comma', ',']] as const)('%s: the keypad key shows "%s" and commits a decimal', (setting, shown) => {
    setDecimalMarkSetting(setting)
    const m = anchored('Line')
    type('2')
    press(KEYPAD_COMMA)
    type('5')
    expect(text(m)).toContain(`2${shown}5`)
    type('Enter')
    expect(lengths(m)).toEqual([2.5])
  })

  it('Period: "2;5" reads 2.5 and shows "2,5"', () => {
    const m = anchored('Line')
    type('2;5')
    expect(text(m)).toContain('2,5')
    expect(blocked(m)).toBeUndefined()
    type('Enter')
    expect(lengths(m)).toEqual([2.5])
  })

  it('Alt held: nothing is translated', () => {
    const m = anchored('Line')
    type('2')
    press({ key: ';', code: 'Semicolon', altKey: true })
    expect(text(m)).toContain('2;')
  })

  it.each([
    ['period', '3;4'],
    ['comma', '3;4'],
  ] as const)('%s: Rectangle "%s" is 3 by 4', (setting, typed) => {
    setDecimalMarkSetting(setting)
    const m = anchored('Rectangle')
    type(typed)
    expect(text(m)).toBe('3 m × 4 m')
    type('Enter')
    expect(sides(m)).toEqual([3, 4])
  })

  it.each(['3,4', '3,'])('Comma: Rectangle "%s" is a square', (typed) => {
    setDecimalMarkSetting('comma')
    const m = anchored('Rectangle')
    type(typed)
    type('Enter')
    const side = typed === '3,4' ? 3.4 : 3
    expect(sides(m)).toEqual([side, side])
  })

  it.each([
    ['period', false],
    ['comma', true],
  ] as const)('%s: after a rectangle, a first comma opens a resize entry: %s', (setting, opens) => {
    setDecimalMarkSetting(setting)
    const m = anchored('Rectangle')
    type('3x4')
    type('Enter')
    expect(captures(m, ',', 'Comma')).toBe(opens)
    // A ";" is a canonical comma, which never opens one.
    expect(captures(m, ';', 'Semicolon')).toBe(false)
  })
})

describe('under a Shift lock', () => {
  it.each([
    ['period', 'US', '<', '2,5'],
    ['comma', 'US', '<', '2,5'],
    ['period', 'German', ';', '2,5'],
    ['comma', 'German', ';', '2,5'],
  ] as const)('%s, %s layout: Shift plus the comma key is the comma', (setting, _layout, key, shown) => {
    setDecimalMarkSetting(setting)
    const m = locked()
    type('2')
    press({ key, code: 'Comma', shiftKey: true })
    type('5')
    expect(text(m)).toContain(shown)
    type('Enter')
    expect(lengths(m)).toEqual([2.5])
  })

  it('Comma: the shifted period key and number row give a decimal shown with a comma', () => {
    setDecimalMarkSetting('comma')
    const m = locked()
    press({ key: '@', code: 'Digit2', shiftKey: true })
    press({ key: '>', code: 'Period', shiftKey: true })
    press({ key: '%', code: 'Digit5', shiftKey: true })
    expect(text(m)).toContain('2,5')
  })
})

// ------------------------------------------------------------------ point 5: idle fallthrough

describe('a key the tool does not capture', () => {
  // Digits 7 to 9 only: 1 to 6 are keymap commands and stop before the tool.
  it.each([
    ['comma', [{ key: '7' }, { key: ',', code: 'Comma' }, { key: '8' }], '7,8'],
    ['comma', [{ key: '7' }, KEYPAD_COMMA, { key: '8' }], '7,8'],
    ['comma', [{ key: '7' }, { key: ';', code: 'Semicolon' }, { key: '8' }], '7;8'],
    ['period', [{ key: '7' }, KEYPAD_COMMA, { key: '8' }], '7.8'],
    ['period', [{ key: '7' }, { key: ';', code: 'Semicolon' }, { key: '8' }], '7,8'],
  ] as const)('%s: reaches the tool translated (%#)', (setting, keys, shown) => {
    // Forced onto the last entry point: the tool claims no key.
    vi.spyOn(WalkTool.prototype, 'capturesKey').mockReturnValue(false)
    setDecimalMarkSetting(setting)
    const m = mount('Walk')
    for (const k of keys) press(k)
    expect(text(m)).toContain(shown)
  })
})

// ------------------------------------------------------------------ eye height

describe('eye height', () => {
  it('Comma: "1,7" shows with a comma', () => {
    setDecimalMarkSetting('comma')
    const m = mount('Walk')
    type('1,7')
    expect(text(m)).toContain('1,7')
    expect(blocked(m)).toBeUndefined()
  })

  it('Period: two marks are red, Enter keeps them, no toast', () => {
    const m = mount('Walk')
    type('1,000.5')
    expect(blocked(m)).toEqual(cantRead('1,000.5'))
    type('Enter')
    expect(text(m)).toContain('1,000.5')
    expect(blocked(m)).toEqual(cantRead('1,000.5'))
    expect(m.toast).not.toHaveBeenCalled()
  })
})

// ------------------------------------------------------------------ fields and dialogs

describe('a focused field or an open dialog', () => {
  it('a field keeps the raw key: nothing is taken or prevented', () => {
    setDecimalMarkSetting('comma')
    const m = mount('Select')
    type('8')
    const input = document.createElement('input')
    input.setAttribute('data-test-owner', '')
    document.body.appendChild(input)
    input.focus()
    const calls = m.measurement.mock.calls.length
    for (const init of [{ key: ';', code: 'Semicolon' }, { key: ',', code: 'Comma' }, KEYPAD_COMMA]) {
      expect(press(init, input), init.key).toBe(true)
    }
    expect(m.measurement.mock.calls.length).toBe(calls)
    expect(input.value).toBe('')
  })

  it('an open dialog: ";" starts no buffer', () => {
    const m = mount('Select')
    const sheet = document.createElement('div')
    sheet.setAttribute('role', 'dialog')
    sheet.setAttribute('aria-modal', 'true')
    sheet.setAttribute('data-test-owner', '')
    document.body.appendChild(sheet)
    expect(press({ key: ';', code: 'Semicolon' })).toBe(true)
    expect(text(m)).toBe('')
  })
})

// ------------------------------------------------------------------ red on the keystroke (16)

describe('red on the keystroke', () => {
  it('Line "1,000.5": red at the period, Backspace clears, no toast', () => {
    const m = anchored('Line')
    type('1,000')
    expect(blocked(m)).toBeUndefined()
    type('.')
    expect(blocked(m)).toEqual(cantRead('1,000.'))
    type('5')
    expect(blocked(m)).toEqual(cantRead('1,000.5'))
    type('Backspace')
    type('Backspace')
    expect(blocked(m)).toBeUndefined()
    expect(m.toast).not.toHaveBeenCalled()
    type('Enter')
    expect(lengths(m)).toEqual([1])
  })

  it('Line "1,000,000": red at the second comma', () => {
    const m = anchored('Line')
    type('1,000')
    expect(blocked(m)).toBeUndefined()
    type(',')
    expect(blocked(m)).toEqual(cantRead('1,000,'))
  })

  it('Comma: Line "2;5" is red at the ";" and quotes what the box shows', () => {
    setDecimalMarkSetting('comma')
    const m = anchored('Line')
    type('2;')
    expect(blocked(m)).toEqual(cantRead('2;'))
    type('5')
    expect(text(m)).toContain('2;5')
    expect(blocked(m)).toEqual(cantRead('2;5'))
  })

  it('Rectangle "3," is unfinished, not red', () => {
    const m = anchored('Rectangle')
    type('3,')
    expect(blocked(m)).toBeUndefined()
  })

  it('Rectangle "1,2,3" is red', () => {
    const m = anchored('Rectangle')
    type('1,2,3')
    expect(blocked(m)).toEqual(cantRead('1,2,3'))
    expect(m.toast).not.toHaveBeenCalled()
  })

  it('Push/Pull is red at once, with no pause', () => {
    const m = mount('Push/Pull', true)
    click(m, CENTER)
    type('1,000.')
    expect(blocked(m)).toEqual(cantRead('1,000.'))
    type('Enter')
    expect(height(m)).toBe(1)
    expect(blocked(m)).toEqual(cantRead('1,000.'))
    expect(m.toast).not.toHaveBeenCalled()
  })
})

// ------------------------------------------------------------------ the Enter gate (17)

describe('the Enter gate', () => {
  it('invalid: Enter is swallowed and the gesture is kept', () => {
    const m = anchored('Line')
    type('1,000.5')
    type('Enter')
    expect(segments(m)).toEqual([])
    expect(text(m)).toContain('1,000.5')
    expect(blocked(m)).toEqual(cantRead('1,000.5'))
    expect(m.toast).not.toHaveBeenCalled()
    // The first point is still down.
    for (let i = 0; i < 7; i++) type('Backspace')
    type('2')
    type('Enter')
    expect(lengths(m)).toEqual([2])
  })

  it('invalid: the next digit replaces the refused value', () => {
    const m = anchored('Line')
    type('1,000.5')
    type('Enter')
    type('3')
    expect(text(m)).toBe('3 m')
    expect(blocked(m)).toBeUndefined()
  })

  it('unfinished with a digit: not red until Enter, then red with no toast', () => {
    const m = anchored('Rectangle')
    type('3,')
    expect(blocked(m)).toBeUndefined()
    type('Enter')
    expect(segments(m)).toEqual([])
    expect(blocked(m)).toEqual(cantRead('3,'))
    expect(m.toast).not.toHaveBeenCalled()
    // A key that changes the buffer ends the red: here a new entry.
    type('3')
    expect(text(m)).toBe('3 m')
    expect(blocked(m)).toBeUndefined()
    type(',4')
    type('Enter')
    expect(sides(m)).toEqual([3, 4])
  })

  it('unfinished: Backspace after the red Enter edits and clears the red', () => {
    const m = anchored('Rectangle')
    type('3,')
    type('Enter')
    type('Backspace')
    expect(text(m)).toBe('3 m')
    expect(blocked(m)).toBeUndefined()
  })

  it('Comma: Rectangle "3;" then Enter is red', () => {
    setDecimalMarkSetting('comma')
    const m = anchored('Rectangle')
    type('3;')
    expect(blocked(m)).toBeUndefined()
    type('Enter')
    expect(segments(m)).toEqual([])
    expect(blocked(m)).toEqual(cantRead('3;'))
    expect(m.toast).not.toHaveBeenCalled()
  })

  it.each(['-', '.'])('unfinished with no digit ("%s"): Enter is as today, not red', (typed) => {
    const m = anchored('Line')
    type(typed)
    type('Enter')
    expect(segments(m)).toEqual([])
    expect(text(m)).toBe(typed)
    expect(blocked(m)).toBeUndefined()
    expect(m.toast).not.toHaveBeenCalled()
  })

  it('a value that reads but cannot be used keeps its toast', () => {
    const m = anchored('Rectangle')
    type('1,000')
    type('Enter')
    expect(segments(m)).toEqual([])
    expect(m.toast).toHaveBeenCalledTimes(1)
  })
})

// ------------------------------------------------------------------ the mark changes (8)

describe('a change of the effective mark', () => {
  const toComma = () => act(() => setDecimalMarkSetting('comma'))

  it('cancels the gesture and empties the box', () => {
    const m = anchored('Line')
    type('2,5')
    toComma()
    expect(text(m)).toBe('')
    expect(blocked(m)).toBeUndefined()
    expect(m.api().isCapturingInput('Enter')).toBe(false)
    type('Enter')
    expect(segments(m)).toEqual([])
  })

  it('clears the host buffer', () => {
    const m = mount('Select')
    type('7,5')
    toComma()
    expect(text(m)).toBe('')
    expect(m.api().isCapturingInput('Backspace')).toBe(false)
  })

  it('clears the field of view entry', () => {
    const m = mount('Zoom')
    type('37,5')
    toComma()
    expect(text(m)).not.toContain('37,5')
    expect(m.api().isCapturingInput('Backspace')).toBe(false)
  })

  it('clears an ended window', () => {
    const m = mount('Push/Pull', true)
    click(m, CENTER)
    type('0.5')
    type('Enter')
    const before = m.scene.history_generation()
    m.scene.add_guide_point(5, 5, 0)
    expect(m.scene.history_generation()).not.toBe(before)
    type('50')
    expect(blocked(m)?.code).toBe('RetypeEnded')
    toComma()
    expect(text(m)).toBe('')
    expect(blocked(m)).toBeUndefined()
    expect(m.api().isCapturingInput('5')).toBe(false)
  })

  it('a setting change that leaves the mark alone cancels nothing', () => {
    const m = anchored('Line')
    type('2.5')
    // Automatic under English is Period.
    act(() => setDecimalMarkSetting('auto'))
    type('Enter')
    expect(lengths(m)).toEqual([2.5])
  })
})
