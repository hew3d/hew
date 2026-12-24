/**
 * Reproducing tests for Eraser and Paint defects that live in the Viewport's
 * wiring. Mounts the REAL `Viewport` over the REAL compiled kernel (the
 * harness of Viewport.undoEnds.test.tsx).
 */

import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import type { NodeRef } from '../panels/treeModel'
import { requiresPreview } from '../test/requiresPreview'
import Viewport, { type ViewportApi } from './Viewport'
import { EraserTool } from '../tools/EraserTool'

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

let seq = 0

function box(scene: Scene): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[-1.5, -1.5], [1.5, -1.5], [1.5, 1.5], [-1.5, 1.5]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

/** `stretched`: the box is a component whose placement is scaled unevenly,
 *  so entering it takes the in-context fallback instead of a session. */
function mount(options: { stretched?: boolean; material?: boolean } = {}) {
  const scene = new Scene()
  const solid = box(scene)
  let instance = 0n
  if (options.stretched === true) {
    scene.make_component(new Uint8Array([0]), new BigUint64Array([solid]))
    instance = [...scene.instance_ids()][0]
    scene.transform_instance(instance, new Float64Array([1.2, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0]))
  }
  const red = scene.add_material('Red', 255, 0, 0, 255)
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  let activeContext: NodeRef[] = []
  let tool = 'Select'
  const props = () => ({
    wasmScene: scene as unknown as WasmScene,
    selectedIds: [],
    apiRef,
    activeContext,
    currentMaterialId: red,
    onEnterContext: (node: NodeRef) => {
      activeContext = [node]
    },
    onMeasurement: vi.fn(),
    onToast: vi.fn(),
    onDocumentChanged: () => {
      ;(apiRef.current as { documentChanged?: () => void } | null)?.documentChanged?.()
    },
  })
  const view = render(<Viewport {...props()} activeTool={tool} activeToolSeq={++seq} />)
  const rerender = () => view.rerender(<Viewport {...props()} activeTool={tool} activeToolSeq={seq} />)
  const switchTool = (next: string) => {
    tool = next
    seq++
    rerender()
  }
  const canvas = view.container.querySelector('canvas')!
  const api = () => apiRef.current!
  const enterStretched = () => {
    act(() => {
      ;(api() as unknown as { runOpenExplodeSessionOrFallback(id: bigint, fallback: NodeRef): void })
        .runOpenExplodeSessionOrFallback(instance, { kind: 'instance', id: instance })
    })
    rerender()
    expect(activeContext).toEqual([{ kind: 'instance', id: instance }])
  }
  return { scene, solid, instance, red, canvas, api, switchTool, enterStretched }
}

type Mounted = ReturnType<typeof mount>
type At = [number, number]
const AWAY: At = [5, 5]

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

function pointer(
  m: Mounted,
  type: 'pointerdown' | 'pointermove' | 'pointerup' | 'pointercancel',
  [x, y]: At,
  opts: { buttons?: number; ctrl?: boolean } = {},
): void {
  const held = type === 'pointerup' || type === 'pointercancel' ? 0 : 1
  const buttons = opts.buttons ?? held
  const ev = new MouseEvent(type, {
    bubbles: true,
    cancelable: true,
    clientX: x,
    clientY: y,
    button: type === 'pointermove' ? -1 : 0,
    buttons,
    ctrlKey: opts.ctrl === true,
    metaKey: opts.ctrl === true,
  })
  Object.defineProperties(ev, { pointerId: { value: 1 }, pointerType: { value: 'mouse' }, isPrimary: { value: true } })
  act(() => {
    m.canvas.dispatchEvent(ev)
  })
}

function click(m: Mounted, at: At, ctrl = false): void {
  pointer(m, 'pointermove', at, { buttons: 0, ctrl })
  pointer(m, 'pointerdown', at, { ctrl })
  pointer(m, 'pointerup', at, { ctrl })
}

/** Creased edges of `object`, found by probing handles. */
function creasedEdges(scene: Scene, object: bigint, instance?: bigint): number {
  let n = 0
  for (let v = 1n; v < 8n; v += 2n) {
    for (let i = 1n; i < 200n; i++) {
      const e = (v << 32n) | i
      const ends = instance === undefined ? scene.edge_endpoints(object, e) : scene.edge_endpoints_in_instance(instance, object, e)
      if (ends !== undefined && scene.edge_is_creased(object, e)) n++
    }
  }
  return n
}

// ------------------------------------------------------------------ tests

describe('Viewport audit: Eraser and Paint', () => {
  // D9
  it('Paint inside an unevenly scaled component paints the clicked face, not the placement', () => {
    const m = mount({ stretched: true })
    m.enterStretched()
    m.switchTool('Paint')
    const top = project(0, 0, 1)
    pointer(m, 'pointermove', top, { buttons: 0 })
    click(m, top)
    expect(m.scene.instance_material(m.instance)).toBe(0xffffffffffffffffn)
  })

  // D18
  it('a document load during an Eraser press abandons it', () => {
    const m = mount()
    m.switchTool('Eraser')
    const front = project(0, -1.5, 1)
    pointer(m, 'pointermove', front, { buttons: 0 })
    pointer(m, 'pointerdown', front)
    act(() => m.api().notifyLoaded())
    pointer(m, 'pointerup', front)
    expect([...m.scene.object_ids()].length).toBe(1)
  })

  // D19
  it('a canceled pointer ends the Eraser press', () => {
    const m = mount()
    m.switchTool('Eraser')
    pointer(m, 'pointermove', AWAY, { buttons: 0 })
    pointer(m, 'pointerdown', AWAY)
    expect(m.api().isCapturingInput('Delete')).toBe(true)
    pointer(m, 'pointercancel', AWAY)
    expect(m.api().isCapturingInput('Delete')).toBe(false)
  })

  it('a pointer canceled after its release reaches no tool', () => {
    const cancel = vi.spyOn(EraserTool.prototype, 'onPointerCancel')
    const m = mount()
    m.switchTool('Eraser')
    click(m, AWAY)
    pointer(m, 'pointercancel', AWAY)
    expect(cancel).not.toHaveBeenCalled()
  })

  // D21
  it('a fast crease drag creases an edge it crossed between two pointer events', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const m = mount()
    m.switchTool('Eraser')
    // Across the box's front upright edge, in one move.
    const [ex, ey] = project(1.5, -1.5, 0.5)
    const from: At = [ex - 40, ey]
    const to: At = [ex + 40, ey]
    pointer(m, 'pointermove', from, { buttons: 0, ctrl: true })
    pointer(m, 'pointerdown', from, { ctrl: true })
    pointer(m, 'pointermove', to, { buttons: 1, ctrl: true })
    pointer(m, 'pointerup', to, { ctrl: true })
    expect(creasedEdges(m.scene, m.solid)).toBeGreaterThan(0)
  })

  // D21 control: the same edge is a crease target when the pointer is on it.
  it('a crease click on that upright edge creases it', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const m = mount()
    m.switchTool('Eraser')
    click(m, project(1.5, -1.5, 0.5), true)
    expect(creasedEdges(m.scene, m.solid)).toBeGreaterThan(0)
  })

  // D12
  it('crease-click on an edge works inside an unevenly scaled component', (ctx) => {
    requiresPreview(ctx, 'smooth')
    const m = mount({ stretched: true })
    m.enterStretched()
    m.switchTool('Eraser')
    click(m, project(0, -1.5, 1), true)
    const member = m.scene.component_member_objects(m.scene.instance_def(m.instance)!)[0]
    // Guard: the member's edges are visible to the count.
    expect(m.scene.edge_endpoints_in_instance(m.instance, member, (1n << 32n) | 1n)).toBeDefined()
    expect(creasedEdges(m.scene, member, m.instance)).toBeGreaterThan(0)
  })
})
