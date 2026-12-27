/**
 * Follow Me through the real Viewport over the real compiled kernel:
 * Ctrl/Cmd+Enter reaches the tool, and a face inside a closed group serves
 * as the path.
 */

import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene } from '../wasm/pkg/wasm_api.js'
import type { Scene as WasmScene } from '../wasm/loader'
import Viewport, { type ViewportApi } from '../viewport/Viewport'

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

/** A free path along x and a small square standing across its start. */
function pathAndProfile(scene: Scene): void {
  const path = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  scene.sketch_add_segment(path, 2.2, 0, 0, 2.2, 2, 0)
  const profile = scene.begin_sketch_on_plane(0, 0, 0, 0, 1, 0)
  const c: Array<[number, number]> = [[2.1, 0], [2.3, 0], [2.3, 0.4], [2.1, 0.4]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(profile, a[0], 0, a[1], b[0], 0, b[1])
  }
}

describe('Follow Me in the viewport', () => {
  for (const mod of ['ctrlKey', 'metaKey'] as const) {
    it(`${mod}+Enter commits a typed partial sweep`, () => {
      const m = mount('Follow Me', { setup: pathAndProfile })
      click(m, project(2.2, 1.5, 0))
      pointer(m, 'pointermove', project(2.2, 0, 0.2), 0)
      key('1')
      const before = [...m.scene.object_ids()].length
      fireEvent.keyDown(document.body, { key: 'Enter', [mod]: true })
      expect(m.toast).not.toHaveBeenCalled()
      expect([...m.scene.object_ids()].length).toBe(before + 1)
    })
  }

  it('takes the face of a solid inside a closed group as the path', () => {
    const m = mount('Follow Me', {
      setup: (scene) => {
        scene.group_nodes(new Uint8Array([0]), new BigUint64Array([...scene.object_ids()]))
      },
    })
    click(m, project(0, 0, 1))
    expect(m.toast).not.toHaveBeenCalled()
    expect((m.api() as unknown as { hasArmedGesture(): boolean }).hasArmedGesture()).toBe(true)
  })

  it('sweeps around a grouped face, and Ctrl leaves the result separate', () => {
    const m = mount('Follow Me', {
      setup: (scene) => {
        scene.group_nodes(new Uint8Array([0]), new BigUint64Array([...scene.object_ids()]))
        // A small square standing just outside the top face's front edge.
        const profile = scene.begin_sketch_on_plane(0, 0, 0, 1, 0, 0)
        const c: Array<[number, number]> = [[-1.7, 0.8], [-1.5, 0.8], [-1.5, 1], [-1.7, 1]]
        for (let i = 0; i < 4; i++) {
          const a = c[i]
          const b = c[(i + 1) % 4]
          scene.sketch_add_segment(profile, 0, a[0], a[1], 0, b[0], b[1])
        }
      },
    })
    click(m, project(0, 0, 1))
    const before = [...m.scene.object_ids()].length
    const at = project(0, -1.65, 0.9)
    pointer(m, 'pointermove', at, 0)
    act(() => {
      for (const type of ['pointerdown', 'pointerup']) {
        const ev = new MouseEvent(type, { bubbles: true, cancelable: true, clientX: at[0], clientY: at[1], button: 0, buttons: type === 'pointerup' ? 0 : 1, ctrlKey: true })
        Object.defineProperties(ev, { pointerId: { value: 1 }, pointerType: { value: 'mouse' }, isPrimary: { value: true } })
        m.canvas.dispatchEvent(ev)
      }
    })
    expect([...m.scene.object_ids()].length).toBe(before + 1)
    expect(m.toast.mock.calls.map((c) => String(c[0]))).toEqual([
      'The solid is inside a group — left as a separate object.',
    ])
  })
})
