/** Committing the annotation editor without changing its text. */

import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import * as THREE from 'three'
import { act, fireEvent, render } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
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

type Opened = { id: bigint | null; initialText: string }

function mount() {
  const scene = new Scene()
  scene.add_leader_text(-1, 0n, new Float64Array([0, 0, 0]), new Float64Array([0.5, 0, 0.5]), 'Note')
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  const onOpen = vi.fn<(info: Opened) => void>()
  const onClose = vi.fn()
  const view = render(
    <Viewport
      wasmScene={scene as unknown as WasmScene}
      selectedIds={[]}
      apiRef={apiRef}
      onOpenAnnotationEditor={onOpen}
      onCloseAnnotationEditor={onClose}
      activeTool="Select"
      activeToolSeq={1}
    />,
  )
  const canvas = view.container.querySelector('canvas')!
  const api = () => apiRef.current!
  const [id] = [...scene.annotation_ids()]
  /** Double-click the label, as a person editing it does. */
  const openEditor = () => {
    const p = api().getAnnotationTextWorldPosition(id)!
    const cam = new THREE.PerspectiveCamera(45, 800 / 600, 0.1, 1000)
    cam.up.set(0, 0, 1)
    cam.position.set(3.5, -3.0, 2.5)
    cam.lookAt(0, 0, 0)
    cam.updateMatrixWorld()
    cam.updateProjectionMatrix()
    const v = new THREE.Vector3(...p).project(cam)
    fireEvent.doubleClick(canvas, { clientX: Math.round((v.x + 1) * 400), clientY: Math.round((1 - v.y) * 300), button: 0 })
    expect(onOpen).toHaveBeenCalledTimes(1)
  }
  const steps = () => scene.history_memory().undo_steps()
  return { scene, api, id, openEditor, steps, onClose }
}

describe('an unchanged annotation edit', () => {
  it('adds no undo step and keeps Redo', () => {
    const m = mount()
    m.scene.add_leader_text(-1, 0n, new Float64Array([2, 0, 0]), new Float64Array([0.5, 0, 0.5]), 'Other')
    act(() => void m.scene.scene_undo())
    const before = m.steps()
    const redo = m.scene.history_memory().redo_steps()
    expect(redo).toBe(1)
    m.openEditor()
    act(() => m.api().commitAnnotationEditorText('Note'))
    expect(m.steps()).toBe(before)
    expect(m.scene.history_memory().redo_steps()).toBe(redo)
  })

  it('still commits changed text', () => {
    const m = mount()
    const before = m.steps()
    m.openEditor()
    act(() => m.api().commitAnnotationEditorText('Changed'))
    expect(m.scene.annotation_text(m.id)).toBe('Changed')
    expect(m.steps()).toBe(before + 1)
  })
})
