// @vitest-environment jsdom
/**
 * A Follow Me drag ends only on pointer-up. A cancelled pointer (touch or pen
 * palm rejection, an OS gesture) never reaches the tool, so the drag stays
 * armed and the release of the next, unrelated click commits the sweep.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { createElement, type MutableRefObject } from 'react'
import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import Viewport, { type ViewportApi } from '../viewport/Viewport'

/** The three.js scene the viewport last handed to its renderer. */
const drawn = vi.hoisted(() => ({ scene: null as unknown }))

vi.mock('three', async (importOriginal) => {
  const actual = await importOriginal<typeof import('three')>()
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
      render: (s: unknown) => { drawn.scene = s },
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
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
  vi.stubGlobal('ResizeObserver', class { observe() {} unobserve() {} disconnect() {} })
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

interface Mounted {
  scene: Scene
  canvas: HTMLCanvasElement
  api: () => ViewportApi
  measurement: ReturnType<typeof vi.fn>
}

let seq = 0

/** A 3 x 3 x 1 box centred on the origin. */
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

function mount(tool: string, setup: (scene: Scene) => void = () => {}): Mounted {
  const scene = new Scene()
  box(scene)
  setup(scene)
  const apiRef: MutableRefObject<ViewportApi | null> = { current: null }
  const measurement = vi.fn()
  const props = {
    wasmScene: scene as unknown as WasmScene,
    selectedIds: [],
    apiRef,
    onMeasurement: measurement,
    onToast: vi.fn(),
    onDocumentChanged: () => {
      ;(apiRef.current as { documentChanged?: () => void } | null)?.documentChanged?.()
    },
  }
  const view = render(createElement(Viewport, { ...props, activeTool: 'Select', activeToolSeq: ++seq }))
  view.rerender(createElement(Viewport, { ...props, activeTool: tool, activeToolSeq: ++seq }))
  const canvas = view.container.querySelector('canvas')
  if (canvas === null || apiRef.current === null) throw new Error('the viewport did not mount')
  return { scene, canvas, api: () => apiRef.current!, measurement }
}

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

function pointer(
  m: Mounted,
  type: 'pointerdown' | 'pointermove' | 'pointerup' | 'pointercancel',
  [x, y]: At,
  buttons?: number,
): void {
  const ev = new MouseEvent(type, {
    bubbles: true,
    cancelable: true,
    clientX: x,
    clientY: y,
    button: type === 'pointermove' && buttons === 0 ? -1 : 0,
    buttons: buttons ?? (type === 'pointerup' || type === 'pointercancel' ? 0 : 1),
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

/** A straight path and a small profile standing on its end. */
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

describe('Follow Me drag and a cancelled pointer', () => {
  it('commits nothing on a later click once the drag pointer was cancelled', () => {
    const m = mount('Follow Me', pathAndProfile)
    click(m, project(2, 1.5, 0)) // the path
    const objects = m.scene.object_ids().length

    const onProfile = project(2.2, 0, 0.2)
    const along = project(2, 1.5, 0)
    pointer(m, 'pointermove', onProfile, 0)
    pointer(m, 'pointerdown', onProfile) // arms the partial-sweep drag
    pointer(m, 'pointermove', along)
    pointer(m, 'pointercancel', along)
    expect(m.scene.object_ids().length).toBe(objects)

    click(m, project(2, 2.5, 0)) // the path again, not a profile
    expect(m.scene.object_ids().length).toBe(objects)
  })
})
