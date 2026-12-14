/**
 * Busy beginning must not close a finished shape's retype window
 * (docs/design/lost-actions.md D26, D40).
 *
 * For each retype tool: commit, start a plugin hold (which runs the busy
 * cancel path), release. With no write in between, typing still reaches the
 * window as it did before (the digit shows, nothing blocked). After a write,
 * the digit shows RetypeEnded. Harness of Viewport.undoEnds.test.tsx.
 */

import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { setBusy } from '../api/busyState'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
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

interface MountOptions {
  /** Select the box before the tool starts (`selectedIds`). */
  select?: boolean
  /** Add more geometry before the viewport mounts. */
  setup?: (scene: Scene) => void
}

function mount(tool = 'Push/Pull', options: MountOptions = {}): Mounted {
  const scene = new Scene()
  box(scene)
  options.setup?.(scene)
  const selectedIds = options.select === true
    ? [...scene.object_ids()].map((id) => ({ kind: 'object' as const, id }))
    : []
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  const measurement = vi.fn()
  const toast = vi.fn()
  const props = {
    wasmScene: scene as unknown as WasmScene,
    selectedIds,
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
  switchTool(tool)
  const canvas = view.container.querySelector('canvas')
  if (canvas === null || apiRef.current === null) throw new Error('the viewport did not mount')
  return { scene, canvas, api: () => apiRef.current!, measurement, toast, switchTool }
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

function key(...keys: string[]): void {
  for (const k of keys) fireEvent.keyDown(document.body, { key: k })
}

const text = (m: Mounted): string | undefined => m.measurement.mock.calls.at(-1)?.[0] as string | undefined
const blocked = (m: Mounted) =>
  (m.measurement.mock.calls.at(-1)?.[1] as { blocked?: { code: string; reason: string } } | undefined)?.blocked
const steps = (m: Mounted): number => m.scene.history_memory().undo_steps()
const heights = (m: Mounted): number[] =>
  [...m.scene.object_ids()].map((id) => Math.round(m.scene.object_bounds(id)[5] * 1000) / 1000)


// ------------------------------------------------------------------ scenarios

interface Scenario {
  /** The name the test shows. */
  label: string
  /** The Preview feature the tool (or its retype window) needs; the production run skips it. */
  feature?: string
  /** Active tool name. */
  tool: string
  /** The RetypeEnded reason the tool shows. */
  reason: string
  /** Commit something so the retype window is open. */
  commit: (m: Mounted) => void
  options?: MountOptions
}

const FINISHED = (name: string) => `${name} already finished. Click to start again.`

const COPIES = 'The copies are already placed. Click to start again.'

/** A tap of Ctrl: the copy toggle of Move and Rotate. */
function tapCtrl(): void {
  fireEvent.keyDown(window, { key: 'Control', ctrlKey: true })
  fireEvent.keyUp(window, { key: 'Control' })
}

const SCENARIOS: Scenario[] = [
  { label: 'Push/Pull', tool: 'Push/Pull', reason: FINISHED('Push/Pull'), commit: (m) => { click(m, CENTER); key('0', '.', '5', 'Enter') } },
  { label: 'Rectangle', tool: 'Rectangle', reason: FINISHED('Rectangle'), commit: (m) => { click(m, CENTER); key('1', ',', '1', 'Enter') } },
  { label: 'Circle', tool: 'Circle', reason: FINISHED('Circle'), commit: (m) => { click(m, CENTER); key('1', 'Enter') } },
  { label: 'Polygon', tool: 'Polygon', reason: FINISHED('Polygon'), commit: (m) => { click(m, CENTER); key('1', 'Enter') } },
  { label: 'Line', tool: 'Line', reason: FINISHED('Line'), commit: (m) => { click(m, CENTER); pointer(m, 'pointermove', [450, 300], 0); key('1', 'Enter') } },
  { label: 'Arc', tool: 'Arc', reason: FINISHED('Arc'), commit: (m) => { click(m, CENTER); click(m, [450, 300]); pointer(m, 'pointermove', [425, 250], 0); click(m, [425, 250]) } },
  { label: 'Offset', tool: 'Offset', reason: FINISHED('Offset'), commit: (m) => { click(m, CENTER); key('0', '.', '1', 'Enter') } },
  { label: 'Protractor', tool: 'Protractor', reason: FINISHED('Protractor'), commit: (m) => { click(m, CENTER); click(m, [450, 300]); key('3', '0', 'Enter') } },
  { label: 'Tape Measure', tool: 'Tape Measure', reason: FINISHED('Tape Measure'), commit: (m) => { click(m, project(0.5, -1.5, 1)); click(m, project(0.5, -0.5, 1)) } },
  { label: 'Revolve', feature: 'revolve', tool: 'Revolve', reason: FINISHED('Revolve'), options: { setup: profileAndAxis }, commit: (m) => { click(m, project(2.5, 0.5, 0)); click(m, project(1.8, 0.2, 0)); click(m, project(1.8, 0.8, 0)); key('Enter') } },
  { label: 'Fillet', feature: 'fillet', tool: 'Fillet', reason: FINISHED('Fillet'), commit: (m) => { click(m, project(0.5, -1.5, 1)); key('0', '.', '1', 'Enter') } },
  { label: 'Path Array', feature: 'path-array', tool: 'Array along Path', reason: FINISHED('Array along Path'), options: { select: true, setup: pathLine }, commit: (m) => { click(m, project(2, 0, 0)); key('3', 'Enter') } },
  { label: 'Project', feature: 'project', tool: 'Project', reason: FINISHED('Project'), options: { setup: shapeAbove }, commit: (m) => { click(m, project(0, 0, 3)); click(m, project(0, 0, 1)); key('0', '.', '1', 'Enter') } },
  { label: 'Move array window', tool: 'Move', reason: COPIES, commit: (m) => { tapCtrl(); click(m, CENTER); pointer(m, 'pointermove', [450, 300], 0); click(m, [450, 300]) } },
  { label: 'Rotate array window', tool: 'Rotate', reason: COPIES, commit: (m) => { tapCtrl(); click(m, CENTER); click(m, [450, 300]); pointer(m, 'pointermove', [450, 250], 0); click(m, [450, 250]) } },
  { label: 'Follow Me', feature: 'follow-me-twist', tool: 'Follow Me', reason: FINISHED('Follow Me'), options: { setup: pathAndProfile }, commit: (m) => { click(m, project(2, 1.5, 0)); click(m, project(2.2, 0, 0.2)) } },
  { label: 'Deform', feature: 'deform', tool: 'Deform', reason: FINISHED('Deform'), options: { select: true }, commit: (m) => { click(m, project(0, 0, 1)); pointer(m, 'pointermove', [450, 250], 0); click(m, [450, 250]) } },
  { label: 'Move', tool: 'Move', reason: FINISHED('Move'), commit: (m) => { click(m, CENTER); pointer(m, 'pointermove', [450, 300], 0); key('1', 'Enter') } },
  { label: 'Rotate', tool: 'Rotate', reason: FINISHED('Rotate'), commit: (m) => { click(m, CENTER); click(m, [450, 300]); key('3', '0', 'Enter') } },
  { label: 'Scale', tool: 'Scale', reason: FINISHED('Scale'), commit: (m) => { click(m, CENTER); click(m, CENTER); key('2', 'Enter') } },
]

/** A closed shape on the ground beside the box, plus a free line next to it. */
function profileAndAxis(scene: Scene): void {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[2, 0], [3, 0], [3, 1], [2, 1]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  scene.sketch_add_segment(sketch, 1.8, 0, 0, 1.8, 1, 0)
}

/** A free line on the ground beside the box: a path. */
function pathLine(scene: Scene): void {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  scene.sketch_add_segment(sketch, 2, -2, 0, 2, 2, 0)
}

/** A small closed shape floating above the box, to project down onto it. */
function shapeAbove(scene: Scene): void {
  const sketch = scene.begin_sketch_on_plane(0, 0, 3, 0, 0, 1)
  const c: Array<[number, number]> = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 3, b[0], b[1], 3)
  }
}

/** A path on the ground and a square profile standing at its start. */
function pathAndProfile(scene: Scene): void {
  const path = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  scene.sketch_add_segment(path, 2, 0, 0, 2, 3, 0)
  const prof = scene.begin_sketch_on_plane(0, 0, 0, 0, 1, 0)
  const c: Array<[number, number, number]> = [[2, 0, 0], [2.4, 0, 0], [2.4, 0, 0.4], [2, 0, 0.4]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(prof, a[0], a[1], a[2], b[0], b[1], b[2])
  }
}


const HOLD = 'dev.hold'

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

/** A plugin command starts and ends: the kernel is held, then the store says so. */
function holdAndRelease(m: Mounted): void {
  const abort = holdKernel(m.scene)
  act(() => {
    setBusy({ plugin: HOLD, pluginName: 'Hold', label: 'Holding', startedAt: 0, cancel: () => {} })
  })
  abort()
  act(() => setBusy(null))
}

afterEach(() => setBusy(null))

describe.each(SCENARIOS)('$label: busy beginning keeps a finished shape\'s retype window', (sc) => {
  beforeEach((ctx) => {
    if (sc.feature !== undefined) requiresPreview(ctx, sc.feature)
  })

  it('a hold released without a write: typing reaches the window as before', () => {
    const m = mount(sc.tool, sc.options)
    const depth = steps(m)
    sc.commit(m)
    expect(steps(m), 'the commit recorded something').toBeGreaterThan(depth)
    expect(m.api().isCapturingInput('4'), 'the window is open after the commit').toBe(true)
    holdAndRelease(m)
    expect(m.api().isCapturingInput('4'), 'the window is still open after the hold').toBe(true)
    m.measurement.mockClear()
    key('4')
    expect(text(m), 'the box shows the typed digit').toContain('4')
    expect(blocked(m)).toBeUndefined()
  })

  it('a hold released after a write: a digit shows RetypeEnded', () => {
    const m = mount(sc.tool, sc.options)
    sc.commit(m)
    holdAndRelease(m)
    m.scene.add_guide_point(5, 5, 0)
    m.measurement.mockClear()
    key('4')
    expect(text(m)).toContain('4')
    expect(blocked(m)).toEqual({ code: 'RetypeEnded', reason: sc.reason })
  })
})
