/**
 * Audit tests: Select, contexts, captured state. Each test fails on the code
 * as it stands. Mounts the real Viewport over the real compiled kernel (the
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
import { ctxGround, ctxOfPlane, invalidatePlaneUnits } from '../tools/planeUnits'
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

interface State {
  activeContext: NodeRef[]
  selectedIds: NodeRef[]
  activeTool: string
}

interface Mounted {
  scene: Scene
  canvas: HTMLCanvasElement
  api: () => ViewportApi
  state: State
  toast: ReturnType<typeof vi.fn>
  selectMany: ReturnType<typeof vi.fn>
  inference: ReturnType<typeof vi.fn>
  switchTool: (tool: string) => void
  setContext: (ctx: NodeRef[], selected?: NodeRef[]) => void
}

let seq = 0

/** A 3 x 3 x 1 box centred on (x, y), or a given size. */
function box(scene: Scene, x = 0, y = 0, half = 1.5): void {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c: Array<[number, number]> = [[-half, -half], [half, -half], [half, half], [-half, half]]
  for (let i = 0; i < 4; i++) {
    const a = c[i]
    const b = c[(i + 1) % 4]
    scene.sketch_add_segment(sketch, x + a[0], y + a[1], 0, x + b[0], y + b[1], 0)
  }
  scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

function mount(setup: (scene: Scene) => void = (s) => box(s), tool = 'Select'): Mounted {
  const scene = new Scene()
  setup(scene)
  const apiRef: React.MutableRefObject<ViewportApi | null> = { current: null }
  const state: State = { activeContext: [], selectedIds: [], activeTool: 'Select' }
  const toast = vi.fn()
  const selectMany = vi.fn()
  const inference = vi.fn()
  let toolSeq = ++seq
  let view: ReturnType<typeof render>
  const element = () => (
    <Viewport
      wasmScene={scene as unknown as WasmScene}
      apiRef={apiRef}
      activeTool={state.activeTool}
      activeToolSeq={toolSeq}
      activeContext={state.activeContext}
      selectedIds={state.selectedIds}
      onToast={toast}
      onInferenceChange={inference}
      onSelect={(node) => { state.selectedIds = node === null ? [] : [node]; rerender() }}
      onSelectMany={(items) => { selectMany(items); state.selectedIds = items as NodeRef[]; rerender() }}
      // App.handleEnterContext / handleExitContext.
      onEnterContext={(node) => { state.activeContext = [...state.activeContext, node]; state.selectedIds = [node]; rerender() }}
      onExitContext={() => { state.activeContext = state.activeContext.slice(0, -1); state.selectedIds = []; rerender() }}
      onDocumentChanged={() => {
        ;(apiRef.current as { documentChanged?: () => void } | null)?.documentChanged?.()
      }}
    />
  )
  const rerender = () => view.rerender(element())
  view = render(element())
  const switchTool = (name: string) => {
    state.activeTool = name
    toolSeq = ++seq
    act(() => { rerender() })
  }
  const setContext = (ctx: NodeRef[], selected: NodeRef[] = []) => {
    state.activeContext = ctx
    state.selectedIds = selected
    act(() => { rerender() })
  }
  if (tool !== 'Select') switchTool(tool)
  const canvas = view.container.querySelector('canvas')
  if (canvas === null || apiRef.current === null) throw new Error('the viewport did not mount')
  return { scene, canvas, api: () => apiRef.current!, state, toast, selectMany, inference, switchTool, setContext }
}

type At = [number, number]
const CENTER: At = [400, 300]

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
    // A browser reports button -1 on a move, held or not.
    button: type === 'pointermove' ? -1 : 0,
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

function doubleClick(m: Mounted, [x, y]: At): void {
  act(() => {
    m.canvas.dispatchEvent(new MouseEvent('dblclick', { bubbles: true, cancelable: true, clientX: x, clientY: y, button: 0 }))
  })
}

function key(...keys: string[]): void {
  for (const k of keys) fireEvent.keyDown(document.body, { key: k })
}

const bounds = (m: Mounted): number[][] =>
  [...m.scene.object_ids()].map((id) => Array.from(m.scene.object_bounds(id)).map((v) => Math.round(v * 1000) / 1000))
const toastCodes = (m: Mounted): unknown[] => m.toast.mock.calls.map((c) => c[1] ?? c[0])
const objectRef = (id: bigint): NodeRef => ({ kind: 'object', id })

/** Ground lines, drawn through the drafting engine as the Line tool does. */
function lines(scene: Scene, segs: Array<[[number, number], [number, number]]>): void {
  const d = scene.draft_begin_ctx(ctxGround(), 'Line')
  for (const [a, b] of segs) scene.draft_add_segment(d, a[0], a[1], 0, b[0], b[1], 0).free()
  scene.draft_end(d)
  invalidatePlaneUnits()
}

// ------------------------------------------------- gestures and history steps

/** Start a two-click gesture of each transform tool on the box. */
const GESTURES: Array<{ tool: string; start: (m: Mounted) => void; finish: At }> = [
  { tool: 'Move', start: (m) => { click(m, CENTER); pointer(m, 'pointermove', [450, 300], 0) }, finish: [450, 300] },
  { tool: 'Rotate', start: (m) => { click(m, CENTER); click(m, [450, 300]); pointer(m, 'pointermove', [450, 250], 0) }, finish: [450, 250] },
  { tool: 'Scale', start: (m) => { click(m, CENTER); click(m, CENTER); pointer(m, 'pointermove', [450, 250], 0) }, finish: [450, 250] },
]

describe.each(GESTURES)('$tool with a gesture in flight', ({ tool, start, finish }) => {
  // A2
  it('ends the gesture on Undo, so the next click does not refuse', () => {
    const m = mount((s) => box(s), tool)
    start(m)
    act(() => { m.api().runUndo() })
    expect([...m.scene.object_ids()], 'the Undo removed the box').toHaveLength(0)
    m.toast.mockClear()
    click(m, finish)
    expect(toastCodes(m)).toEqual([])
  })

  // A2
  it('ends the gesture when another document is loaded, leaving the new model alone', () => {
    const m = mount((s) => box(s), tool)
    start(m)
    const other = new Scene()
    box(other, 0.4, 0.4, 0.8)
    const bytes = other.save()
    act(() => {
      m.scene.load(bytes)
      m.api().notifyLoaded()
    })
    m.setContext([], [])
    const before = bounds(m)
    click(m, finish)
    expect(bounds(m)).toEqual(before)
  })
})

describe('Select drag-to-move', () => {
  // A7
  it('ends when Undo removes what is being dragged', () => {
    const m = mount()
    pointer(m, 'pointerdown', CENTER)
    pointer(m, 'pointermove', [450, 300])
    act(() => { m.api().runUndo() })
    m.toast.mockClear()
    pointer(m, 'pointerup', [460, 300])
    expect(toastCodes(m)).toEqual([])
  })

  // A16
  it('does not move anything after a tool key pressed before the drag threshold', () => {
    const m = mount()
    const before = bounds(m)
    pointer(m, 'pointerdown', CENTER)
    m.switchTool('Rotate')
    pointer(m, 'pointermove', [450, 300])
    pointer(m, 'pointerup', [450, 300])
    expect(bounds(m)).toEqual(before)
  })

  // A15
  it('keeps the tool picked during a drag once the button is released', () => {
    const reference = mount()
    reference.switchTool('Rotate')
    const rotateCursor = reference.canvas.style.cursor
    const m = mount()
    pointer(m, 'pointerdown', CENTER)
    pointer(m, 'pointermove', [450, 300])
    m.switchTool('Rotate')
    pointer(m, 'pointerup', [450, 300])
    expect(m.canvas.style.cursor).toBe(rotateCursor)
  })
})

// -------------------------------------------------------------------- locked

describe('Select on a locked solid', () => {
  // A13, A18
  it('says it is locked beside the cursor before any press', () => {
    const m = mount((s) => {
      box(s)
      s.set_nodes_locked(new Uint8Array([0]), new BigUint64Array([...s.object_ids()]), true)
    })
    pointer(m, 'pointermove', [395, 300], 0)
    pointer(m, 'pointermove', CENTER, 0)
    const last = m.inference.mock.calls.at(-1)?.[0] as { hint?: string } | null | undefined
    expect(last?.hint).toMatch(/lock/i)
  })
})

// ---------------------------------------------------------------- annotations

function dimension(scene: Scene, text: string): bigint {
  return scene.add_linear_dimension(
    -1, 0n, new Float64Array([-1, 0, 0]),
    -1, 0n, new Float64Array([1, 0, 0]),
    new Float64Array([0, -0.5, 0]),
    new Float64Array([0, 0, 0, 0, 0, 1]),
    text,
  )
}
function retext(scene: Scene, id: bigint, offsetY: number, text: string): void {
  scene.update_linear_dimension(
    id,
    -1, 0n, new Float64Array([-1, 0, 0]),
    -1, 0n, new Float64Array([1, 0, 0]),
    new Float64Array([0, offsetY, 0]),
    new Float64Array([0, 0, 0, 0, 0, 1]),
    text,
  )
}

function withDimension(): { m: Mounted; id: bigint; at: At } {
  let id = 0n
  const m = mount((s) => {
    id = dimension(s, 'A')
    retext(s, id, -0.5, 'B')
  })
  const p = m.api().getAnnotationTextWorldPosition(id)
  if (p === null) throw new Error('no dimension text')
  return { m, id, at: project(p[0], p[1], p[2]) }
}

describe('dragging a dimension', () => {
  // A8
  it('does not take back an Undo made during the drag', () => {
    const { m, id, at } = withDimension()
    // Control: the drag works, so the failure below is the Undo's alone.
    pointer(m, 'pointerdown', at)
    pointer(m, 'pointermove', [at[0], at[1] + 40])
    pointer(m, 'pointerup', [at[0], at[1] + 40])
    expect(m.scene.annotation_offset(id)![1], 'the drag moved it').not.toBeCloseTo(-0.5)
    act(() => { m.api().runUndo() })
    pointer(m, 'pointerdown', at)
    pointer(m, 'pointermove', [at[0] + 30, at[1] + 30])
    act(() => { m.api().runUndo() })
    expect(m.scene.annotation_text_override(id)).toBe('A')
    pointer(m, 'pointerup', [at[0] + 30, at[1] + 30])
    expect(m.scene.annotation_text_override(id)).toBe('A')
  })
})

describe('the dimension text editor', () => {
  // A17
  it('does not take back an Undo made while it is open', () => {
    let id = 0n
    const m = mount((s) => {
      id = dimension(s, 'A')
      retext(s, id, -0.9, 'A')
    })
    const p = m.api().getAnnotationTextWorldPosition(id)!
    doubleClick(m, project(p[0], p[1], p[2]))
    act(() => { m.api().runUndo() })
    expect(m.scene.annotation_offset(id)![1]).toBeCloseTo(-0.5)
    act(() => { m.api().commitAnnotationEditorText('typed') })
    expect(m.scene.annotation_offset(id)![1]).toBeCloseTo(-0.5)
  })
})

// --------------------------------------------------------- groups, components

describe('looking into a group and leaving it unchanged', () => {
  // A11
  it('keeps what can be redone', () => {
    const m = mount((s) => {
      box(s, 0, 0, 0.5)
      box(s, 3, 3, 0.5)
    })
    act(() => { m.api().runGroup([objectRef(m.scene.object_ids()[0])]) })
    act(() => { m.api().runGroup([objectRef(m.scene.object_ids()[1])]) })
    act(() => { m.api().runUndo() })
    expect(m.scene.redo_depth()).toBeGreaterThan(0)
    act(() => { m.api().runOpenGroupSession(m.scene.group_ids()[0]) })
    act(() => { m.api().runCloseInnermostSession() })
    expect(m.scene.redo_depth()).toBeGreaterThan(0)
  })
})

describe('a line drawn inside an open component', () => {
  // A10
  it('can be double-clicked without the component closing', () => {
    let instance = 0n
    const m = mount((s) => {
      box(s, 0, 0, 0.5)
      instance = s.make_component(new Uint8Array([0]), new BigUint64Array([...s.object_ids()]))
    })
    const inst = [...m.scene.instance_ids()][0]
    expect(instance).toBeDefined()
    act(() => { m.api().runOpenExplodeSession(inst) })
    expect(m.api().sessionStack()).toHaveLength(1)
    act(() => {
      lines(m.scene, [[[1, -1], [1, 1]]])
      m.api().refreshScene()
      m.api().refreshSketches()
      m.api().refreshSessionScope()
    })
    click(m, project(1, 0, 0))
    expect(m.state.selectedIds, 'the click picks the drawn line').toHaveLength(1)
    doubleClick(m, project(1, 0, 0))
    expect(m.api().sessionStack()).toHaveLength(1)
  })
})

/** A two-solid component whose one placement is scaled unevenly (no session
 *  can open: a double-click falls back to editing through the instance), and a
 *  third solid beside it. */
function unevenComponent(): { m: Mounted; instance: bigint; def: bigint } {
  const m = mount((s) => {
    box(s, -0.7, 0, 0.5)
    box(s, 0.7, 0, 0.5)
    s.make_component(new Uint8Array([0, 0]), new BigUint64Array([...s.object_ids()]))
    s.transform_selection(
      new Uint8Array([2]),
      new BigUint64Array([...s.instance_ids()]),
      new BigUint64Array(),
      new Float64Array([1, 0, 0, 0, 0, 1.5, 0, 0, 0, 0, 1, 0]),
    )
    box(s, 0, 3, 0.4)
  })
  const instance = [...m.scene.instance_ids()][0]
  const def = m.scene.instance_def(instance)!
  act(() => { m.api().runOpenExplodeSessionOrFallback(instance, { kind: 'instance', id: instance }) })
  if (m.state.activeContext.length !== 1 || m.api().sessionStack().length !== 0) {
    throw new Error('expected the in-context fallback')
  }
  return { m, instance, def }
}
const members = (m: Mounted, def: bigint): bigint[] => [...m.scene.component_member_objects(def)]

describe('editing through an unevenly scaled component', () => {
  // A12
  it('deletes a member that was double-clicked and then deleted', () => {
    const { m, def } = unevenComponent()
    m.toast.mockClear()
    const at = project(0.7, 0, 1)
    click(m, at)
    doubleClick(m, at)
    expect(m.state.selectedIds, 'a member is selected').toHaveLength(1)
    act(() => { m.api().runDelete(m.state.selectedIds) })
    expect(toastCodes(m)).toEqual([])
    expect(members(m, def)).toHaveLength(1)
  })

  // A5
  it('does not answer Delete of every member with a last-member error', () => {
    const { m, def } = unevenComponent()
    m.toast.mockClear()
    act(() => { m.api().runDelete(members(m, def).map(objectRef)) })
    expect(toastCodes(m)).toEqual([])
  })

  // A22
  it('deletes a solid outside the component that was picked in the Outliner', () => {
    const { m, def } = unevenComponent()
    const inside = new Set(members(m, def))
    const outside = [...m.scene.object_ids()].filter((id) => !inside.has(id))
    expect(outside).toHaveLength(1)
    m.toast.mockClear()
    act(() => { m.api().runDelete([objectRef(outside[0])]) })
    expect(toastCodes(m)).toEqual([])
    expect([...m.scene.object_ids()]).not.toContain(outside[0])
  })
})

describe('Edit Vertex chosen inside a component', () => {
  // F10
  it('moves a point drawn in the component being edited', () => {
    const m = mount((s) => {
      box(s, -1.5, 0, 0.5)
      s.make_component(new Uint8Array([0]), new BigUint64Array([...s.object_ids()]))
      const [inst] = [...s.instance_ids()]
      const d = s.draft_begin_ctx(ctxOfPlane([0, 0, 0], [0, 0, 1], inst) as string, 'Line')
      s.draft_add_segment(d, 0, 0, 0, 1, 0, 0).free()
      s.draft_end(d)
      invalidatePlaneUnits()
    })
    const [inst] = [...m.scene.instance_ids()]
    const comp = m.scene.instance_def(inst)!
    m.setContext([{ kind: 'instance', id: inst }])
    m.switchTool('Edit Vertex')
    m.toast.mockClear()
    click(m, project(1, 0, 0))
    pointer(m, 'pointermove', project(1, 0.5, 0), 0)
    click(m, project(1, 0.5, 0))
    expect(toastCodes(m)).toEqual([])
    const ys = [...m.scene.component_member_sketches(comp)]
      .flatMap((s) => [...m.scene.sketch_lines(s)].filter((_, i) => i % 3 === 1))
    expect(Math.max(...ys)).toBeCloseTo(0.5, 1)
  })
})

// ------------------------------------------------------- retype and pick memos

describe('Push/Pull retype with the pointer held still', () => {
  it('resolves what is under the pointer afresh after the push it redid', () => {
    const errors: string[] = []
    const onError = (e: ErrorEvent): void => { errors.push(e.message); e.preventDefault() }
    window.addEventListener('error', onError)
    try {
      const m = mount((s) => box(s), 'Rectangle')
      click(m, project(-0.5, -0.5, 1))
      click(m, project(0.5, 0.5, 1))
      m.switchTool('Push/Pull')
      click(m, project(0, 0, 1))
      // Inside the drawn square, so the ray goes down the pocket afterwards.
      pointer(m, 'pointermove', project(0, 0, 0.85), 0)
      key('0', '.', '4', 'Enter')
      /** Height of the pocket's floor. */
      const floor = (): number => {
        const hit = m.scene.pick_face(0, 0, 5, 0, 0, -1)!
        const z = 5 - hit.depth()
        hit.free()
        return z
      }
      expect(floor()).toBeCloseTo(0.6, 5)
      key('0', '.', '6', 'Enter')
      expect(floor()).toBeCloseTo(0.4, 5)
      key('0', '.', '2', 'Enter')
      expect(floor()).toBeCloseTo(0.8, 5)
      expect(errors).toEqual([])
      expect(m.toast).not.toHaveBeenCalled()
    } finally {
      window.removeEventListener('error', onError)
    }
  })
})
