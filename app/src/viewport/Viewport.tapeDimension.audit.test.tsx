/**
 * Tape Measure and Dimension audit oracles (area E) that need the host: the
 * REAL `Viewport` over the REAL compiled kernel (the harness of
 * Viewport.undoEnds.test.tsx).
 */

import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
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
  vi.restoreAllMocks()
})

/** A box x0..x1 by y0..y1, `h` high. */
function box(scene: Scene, x0: number, y0: number, x1: number, y1: number, h = 1): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  rect(scene, sketch, x0, y0, x1, y1)
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], h)
}

function rect(scene: Scene, sketch: bigint, x0: number, y0: number, x1: number, y1: number): void {
  const c: Array<[number, number]> = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
}

let seq = 0

/** The main box is x, y in -1.5..1.5, 1 m high; `setup` adds more. */
function mount(tool: string, setup?: (scene: Scene) => void) {
  const scene = new Scene()
  box(scene, -1.5, -1.5, 1.5, 1.5)
  setup?.(scene)
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  const toast = vi.fn()
  const armed = vi.fn()
  const measurement = vi.fn()
  const dismissed = vi.fn()
  const guidePlaced = vi.fn()
  const props = {
    wasmScene: scene as unknown as WasmScene,
    selectedIds: [],
    apiRef,
    onMeasurement: measurement,
    onToast: toast,
    onRescaleArmed: armed,
    onRescaleDismissed: dismissed,
    onGuidePlaced: guidePlaced,
    onDocumentChanged: () => {
      ;(apiRef.current as { documentChanged?: () => void } | null)?.documentChanged?.()
    },
  }
  const view = render(<Viewport {...props} activeTool="Select" activeToolSeq={++seq} />)
  const switchTool = (t: string) => {
    view.rerender(<Viewport {...props} activeTool={t} activeToolSeq={++seq} />)
  }
  switchTool(tool)
  const canvas = view.container.querySelector('canvas')
  if (canvas === null || apiRef.current === null) throw new Error('the viewport did not mount')
  return { scene, canvas, api: () => apiRef.current!, toast, armed, measurement, dismissed, guidePlaced, switchTool }
}

type Mounted = ReturnType<typeof mount>
type At = [number, number]

/** Screen pixel of a world point under the viewport's home camera. */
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
  act(() => { m.canvas.dispatchEvent(ev) })
}

function click(m: Mounted, at: At): void {
  pointer(m, 'pointermove', at, 0)
  pointer(m, 'pointerdown', at)
  pointer(m, 'pointerup', at)
}

function key(...keys: string[]): void {
  for (const k of keys) fireEvent.keyDown(document.body, { key: k })
}

/** The toasts a person saw. */
const toasts = (m: Mounted): string[] => m.toast.mock.calls.map((c) => String(c[0]))
const undo = (m: Mounted): void => { act(() => { m.api().runUndo() }) }
const annotations = (m: Mounted): number => m.scene.annotation_ids().length

/** A small box to the right of the main one; its near corner is (2, -1.5, 1). */
const sideBox = (scene: Scene): bigint => box(scene, 2, -1.5, 2.5, -1)

const A: [number, number, number] = [1.5, -1.5, 1]

describe('Dimension gesture and the host', () => {
  // E5
  it('after Undo removed its first point, the last click is not refused', () => {
    const m = mount('Dimension')
    click(m, project(...A))
    undo(m)
    click(m, project(2.5, 0, 0))
    pointer(m, 'pointermove', project(2.5, -1.5, 0), 0)
    click(m, project(2.5, -1.5, 0))
    expect(toasts(m)).toEqual([])
  })

  // E15
  it('after Undo removed the circle, places no radius dimension for it', () => {
    let drawn = 0n
    const m = mount('Dimension', (scene) => {
      drawn = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
      const draft = scene.draft_begin_sketch(drawn, 'Circle')
      const P = (i: number): [number, number] => [
        2.5 + 0.5 * Math.cos((i / 24) * 2 * Math.PI), 0.5 * Math.sin((i / 24) * 2 * Math.PI),
      ]
      scene.draft_begin_curve_with(draft, new Float64Array([2.5, 0, 0]), 0.5)
      for (let i = 0; i < 24; i++) {
        const a = P(i)
        const b = P(i + 1)
        scene.draft_add_segment(draft, a[0], a[1], 0, b[0], b[1], 0).free()
      }
      scene.draft_end_curve(draft)
      scene.draft_end(draft)
    })
    click(m, project(2.5, -0.5, 0))
    undo(m)
    expect([...m.scene.sketch_ids()].flatMap((s) => [...m.scene.sketch_lines(s)])).toEqual([])
    pointer(m, 'pointermove', project(2.5, -1.5, 0), 0)
    click(m, project(2.5, -1.5, 0))
    expect(annotations(m)).toBe(0)
  })

  // E7
  it('does not carry over into a newly loaded document', () => {
    const m = mount('Dimension')
    click(m, project(...A))
    act(() => { m.api().notifyLoaded() })
    click(m, project(1.5, 1.5, 1))
    pointer(m, 'pointermove', project(2.5, 0, 1), 0)
    click(m, project(2.5, 0, 1))
    expect(annotations(m)).toBe(0)
  })
})

describe('Tape Measure resize and the host', () => {
  // E4
  it('a typed resize after an edit moved a measured point uses the current distance', () => {
    let side = 0n
    const m = mount('Tape Measure', (scene) => { side = sideBox(scene) })
    click(m, project(...A))
    click(m, project(2, -1.5, 1))
    m.scene.transform_object(side, new Float64Array([1, 0, 0, 0.5, 0, 1, 0, 0, 0, 0, 1, 0]))
    act(() => { (m.api() as unknown as { documentChanged(): void }).documentChanged() })
    key('2', 'Enter')
    // Either no resize is offered, or it is computed from the 1 m now between the two corners.
    const current = m.armed.mock.calls.map((c) => (c[0] as { currentDistance: number }).currentDistance)
    for (const d of current) expect(d).toBeCloseTo(1, 6)
  })

  // E9
  it('a confirmation left open across Undo does not apply the old factor', () => {
    let side = 0n
    const m = mount('Tape Measure', (scene) => {
      side = sideBox(scene)
      scene.transform_object(side, new Float64Array([1, 0, 0, 0.5, 0, 1, 0, 0, 0, 0, 1, 0]))
    })
    click(m, project(...A))
    click(m, project(2.5, -1.5, 1))
    key('2', 'Enter')
    expect(m.armed).toHaveBeenCalledTimes(1)
    undo(m)
    expect(m.dismissed).toHaveBeenCalledTimes(1)
    act(() => { m.api().confirmPendingRescale(false, null) })
    const main = [...m.scene.object_ids()].find((id) => id !== side)!
    const mainWidth = m.scene.object_bounds(main)[3] - m.scene.object_bounds(main)[0]
    // Gap between the two measured corners, as the model stands now.
    const gap = m.scene.object_bounds(side)[0] - m.scene.object_bounds(main)[3]
    const untouched = Math.abs(mainWidth - 3) < 1e-6
    expect(untouched || Math.abs(gap - 2) < 1e-6, `main box width is now ${mainWidth}`).toBe(true)
  })

  // E9
  it('Redo closes an open confirmation and leaves no guide behind', () => {
    const m = mount('Tape Measure', (scene) => { sideBox(scene) })
    m.scene.add_guide_point(5, 5, 0)
    m.scene.scene_undo().free()
    click(m, project(...A))
    click(m, project(2, -1.5, 1))
    key('2', 'Enter')
    expect(m.armed).toHaveBeenCalledTimes(1)
    act(() => { m.api().runRedo() })
    expect(m.dismissed).toHaveBeenCalledTimes(1)
    // Only the redone guide point; dismissing commits nothing of its own.
    expect(m.scene.guide_ids().length).toBe(1)
    expect(m.scene.can_scene_redo()).toBe(false)
  })

  // E19
  it('closes the confirmation when the tool is put away', () => {
    const m = mount('Tape Measure', (scene) => { sideBox(scene) })
    click(m, project(...A))
    click(m, project(2, -1.5, 1))
    key('2', 'Enter')
    expect(m.dismissed).not.toHaveBeenCalled()
    m.switchTool('Select')
    expect(m.dismissed).toHaveBeenCalledTimes(1)
  })

  // E20
  it('tells the host when it places a guide', () => {
    const m = mount('Tape Measure')
    click(m, project(2.5, 0, 0))
    expect(m.guidePlaced).not.toHaveBeenCalled()
    click(m, project(2.5, 1, 0))
    expect(m.scene.guide_ids().length).toBeGreaterThan(0)
    expect(m.guidePlaced).toHaveBeenCalled()
  })

  it('a resize moves the section plane once, and Undo and Redo move it back and forth', () => {
    let side = 0n
    const m = mount('Tape Measure', (scene) => { side = sideBox(scene) })
    const start = { origin: [0.3, 0.1, 0.7] as [number, number, number], normal: [0, 0, 1] as [number, number, number], active: true }
    act(() => { m.api().setSectionPlane(start) })
    m.scene.set_section_plane(...start.origin, ...start.normal, true)
    m.scene.add_scene(undefined, 0b01000, undefined, undefined, undefined)
    const sceneOrigin = () => (JSON.parse(m.scene.scenes_json()) as Array<{ section: { origin: number[] } }>)[0].section.origin
    const kernelPlane = () => JSON.parse(m.scene.section_plane_json()!) as { origin: number[] }

    click(m, project(...A))
    click(m, project(2, -1.5, 1))
    key('2', 'Enter')
    const factor = (m.armed.mock.calls[0][0] as { factor: number }).factor
    act(() => { m.api().confirmPendingRescale(false, null) })
    expect(m.scene.object_bounds(side)[3]).not.toBeCloseTo(3, 3)
    const resized = m.api().getSectionState()!
    resized.origin.forEach((v, i) => { expect(v).toBeCloseTo(start.origin[i] * factor, 9) })
    expect(kernelPlane().origin).toEqual(resized.origin)
    expect(sceneOrigin()).toEqual(resized.origin)

    undo(m)
    expect(m.api().getSectionState()).toEqual(start)
    expect(sceneOrigin()).toEqual(start.origin)
    act(() => { m.api().runRedo() })
    expect(m.api().getSectionState()).toEqual(resized)

    // A plane moved after the resize stays where the person put it.
    const moved = { ...start, origin: [0, 0, 5] as [number, number, number] }
    act(() => { m.api().setSectionPlane(moved) })
    m.scene.set_section_plane(...moved.origin, ...moved.normal, true)
    undo(m)
    expect(m.api().getSectionState()).toEqual(moved)
  })

  it('a resize undone and redone through the API moves the section cut with it', () => {
    const m = mount('Tape Measure', (scene) => { sideBox(scene) })
    const start = { origin: [0.3, 0.1, 0.7] as [number, number, number], normal: [0, 0, 1] as [number, number, number], active: true }
    act(() => { m.api().setSectionPlane(start) })
    m.scene.set_section_plane(...start.origin, ...start.normal, true)

    click(m, project(...A))
    click(m, project(2, -1.5, 1))
    key('2', 'Enter')
    act(() => { m.api().confirmPendingRescale(false, null) })
    const resized = m.api().getSectionState()!
    expect(resized).not.toEqual(start)

    const conn = m.scene.api_connection_open()
    let id = 0
    const send = (method: string, params: object = {}) => {
      m.scene.api_dispatch(conn, JSON.stringify({ jsonrpc: '2.0', id: ++id, method, params }))
      act(() => { m.api().refreshScene() })
    }
    send('hew.meta.hello', { protocol: 1 })
    send('hew.doc.attach')
    send('hew.history.undo')
    expect(m.api().getSectionState()).toEqual(start)
    send('hew.history.redo')
    expect(m.api().getSectionState()).toEqual(resized)
  })

  // E16
  it('does not offer a resize from a first point that Undo removed', () => {
    const m = mount('Tape Measure', (scene) => { sideBox(scene) })
    click(m, project(2, -1.5, 1))
    undo(m)
    click(m, project(...A))
    key('4', 'Enter')
    expect(m.armed).not.toHaveBeenCalled()
  })

  // E10
  it('offers a resize from a measurement of the open group\'s own drawing', () => {
    const m = mount('Select')
    const group = m.scene.group_nodes(new Uint8Array([0]), new BigUint64Array([[...m.scene.object_ids()][0]]))
    act(() => {
      m.api().refreshScene()
      expect(m.api().runOpenGroupSession(group)).toEqual({ ok: true })
    })
    act(() => {
      const drawn = m.scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
      rect(m.scene, drawn, 0, -2.4, 0.8, -2)
      m.api().refreshSketches()
      m.api().refreshSessionScope()
    })
    m.switchTool('Tape Measure')
    click(m, project(0, -2.4, 0))
    click(m, project(0.8, -2.4, 0))
    expect(m.measurement.mock.calls.at(-1)?.[0]).toBe('0.8 m')
    key('2', 'Enter')
    expect(toasts(m)).toEqual([])
    expect(m.armed).toHaveBeenCalledTimes(1)
  })
})
