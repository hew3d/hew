/**
 * View ▸ Hide Rest of Model (docs/design/v16/working-in-a-model.md, decisions 3
 * to 11) over the real App, Viewport, SceneRenderer and compiled kernel; only
 * the WebGL renderer is a stub. "Hidden" is read two ways: the kernel no longer
 * picks a solid (a downward ray misses it), and the renderer leaves its edges
 * out of what is visible (`collectPrintEdgeSegments`).
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { createElement, type ComponentProps } from 'react'
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest'
import init, { Scene } from './wasm/pkg/wasm_api.js'
import type Viewport from './viewport/Viewport'
import type { NodeRef } from './panels/treeModel'
import App from './App'
import { SceneRenderer } from './viewport/SceneRenderer'
import type { ViewportApi } from './viewport/Viewport'
import { getHideRestOfModel, setHideRestOfModel } from './settings/view'
import { watchedShape } from './linkedNoticeReach'

const held = vi.hoisted(() => ({ scene: null as unknown, props: null as unknown }))

vi.mock('./wasm/loader', () => ({
  loadKernel: vi.fn(() => Promise.resolve({ version: () => '0.1.0-test', demo_mesh: vi.fn(), newScene: () => held.scene })),
}))
vi.mock('./wasm/kernelMemory', () => ({ kernelMemoryBytes: vi.fn(() => null), setKernelMemory: vi.fn() }))
vi.mock('./viewport/Viewport', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./viewport/Viewport')>()
  return {
    ...actual,
    default: (props: ComponentProps<typeof Viewport>) => {
      held.props = props
      return createElement(actual.default, props)
    },
  }
})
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
  await init({ module_or_path: await readFile(resolve(here, 'wasm/pkg/wasm_api_bg.wasm')) })
  vi.stubGlobal('ResizeObserver', class {
    observe() {}
    unobserve() {}
    disconnect() {}
  })
  for (const [prop, value] of [['clientWidth', 800], ['clientHeight', 600]] as const) {
    Object.defineProperty(HTMLElement.prototype, prop, { configurable: true, get: () => value })
  }
  Element.prototype.scrollIntoView = () => {}
  HTMLCanvasElement.prototype.getContext = (() => null) as typeof HTMLCanvasElement.prototype.getContext
  document.elementFromPoint = () => null
})

afterEach(() => {
  cleanup()
  setHideRestOfModel(false)
  vi.restoreAllMocks()
  localStorage.clear()
})

const OBJECT = 0

/** A unit cube with its low corner at (x, 0, 0). */
function box(scene: Scene, x: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[x, 0], [x + 1, 0], [x + 1, 1], [x, 1]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

const group = (scene: Scene, ...ids: bigint[]) =>
  scene.group_nodes(new Uint8Array(ids.map(() => OBJECT)), new BigUint64Array(ids))

/** Boxes a and b in one group, box c loose; they stand at x = 0, 3 and 6. */
function grouped() {
  const scene = new Scene()
  const [a, b, c] = [0, 3, 6].map((x) => box(scene, x))
  return { scene, a, b, c, g: group(scene, a, b) }
}

const props = () => held.props as ComponentProps<typeof Viewport>
const select = (...nodes: NodeRef[]) => act(() => { props().onSelectMany!(nodes, 'replace') })
const viewport = (): ViewportApi => props().apiRef!.current!
const harness = () => window.__hew_test!

let renderers: () => SceneRenderer
let scene: Scene

async function open(made: Scene): Promise<void> {
  const spy = vi.spyOn(SceneRenderer.prototype, 'setActiveContext')
  renderers = () => spy.mock.contexts.at(-1) as SceneRenderer
  const bytes = made.save()
  scene = made
  held.scene = made
  held.props = null
  render(<App />)
  await waitFor(() => expect(held.props).not.toBeNull())
  await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
  act(() => { harness().load(Array.from(bytes)) })
}

/** Whether a ray straight down over the cube at x hits anything the kernel still offers to snap and pick. */
const picked = (x: number, y = 0.5) => scene.pick_face(x + 0.5, y, 10, 0, 0, -1) !== undefined

/** Whether any visible solid edge starts or ends on the footprint of the cube at x. */
function drawn(x: number): boolean {
  const s = renderers().collectPrintEdgeSegments()
  for (let i = 0; i < s.length; i += 3) {
    if (s[i] > x - 0.01 && s[i] < x + 1.01 && s[i + 1] > -0.01 && s[i + 1] < 1.01) return true
  }
  return false
}

/** `[kernel offers it, renderer draws it]` for each cube. */
const seen = (...xs: number[]) => xs.map((x) => [picked(x), drawn(x)])
const SHOWN = [true, true]
const GONE = [false, false]

function viewMenuHideRest(): void {
  const bar = within(screen.getByTestId('menu-bar'))
  fireEvent.click(bar.getByText('View'))
  fireEvent.mouseDown(bar.getByText(/Hide Rest of Model$/))
}

const row = (node: string) => document.querySelector(`[data-drop-target="${node}"]`) as HTMLElement

/** Opens a context the way a person does from the Outliner. */
function enter(node: string): void {
  fireEvent.doubleClick(within(row(node)).getAllByText(/./).at(0)!)
}

const depth = () => Math.max(scene.session_stack().length, props().activeContext?.length ?? 0)

/** Escape until one level has closed. */
function leave(): void {
  const before = depth()
  for (let i = 0; i < 3 && depth() === before; i++) fireEvent.keyDown(window, { key: 'Escape' })
  expect(depth()).toBeLessThan(before)
}

describe('Hide Rest: what the rest is', () => {
  it('leaves everything while the setting is off', async () => {
    const { scene: s, g } = grouped()
    await open(s)
    enter(`group:${g}`)
    expect(depth()).toBe(1)
    expect(seen(0, 3, 6)).toEqual([SHOWN, SHOWN, SHOWN])
  })

  it('changes nothing at the top level', async () => {
    const { scene: s } = grouped()
    await open(s)
    viewMenuHideRest()
    expect(getHideRestOfModel()).toBe(true)
    expect(seen(0, 3, 6)).toEqual([SHOWN, SHOWN, SHOWN])
  })

  it('takes what is outside an open group, and gives it back when toggled off or left', async () => {
    const { scene: s, g } = grouped()
    await open(s)
    enter(`group:${g}`)
    viewMenuHideRest()
    expect(seen(0, 3, 6)).toEqual([SHOWN, SHOWN, GONE])
    viewMenuHideRest()
    expect(seen(0, 3, 6)).toEqual([SHOWN, SHOWN, SHOWN])
    viewMenuHideRest()
    leave()
    expect(seen(0, 3, 6)).toEqual([SHOWN, SHOWN, SHOWN])
  })

  it('applies on entering when the setting was already on', async () => {
    const { scene: s, g } = grouped()
    setHideRestOfModel(true)
    await open(s)
    enter(`group:${g}`)
    expect(seen(0, 3, 6)).toEqual([SHOWN, SHOWN, GONE])
  })

  it('applies inside a loose object’s context', async () => {
    const { scene: s, c } = grouped()
    setHideRestOfModel(true)
    await open(s)
    enter(`object:${c}`)
    expect(props().activeContext).toEqual([{ kind: 'object', id: c }])
    expect(seen(0, 3, 6)).toEqual([GONE, GONE, SHOWN])
  })

  it('takes every level above the context and follows entering deeper and leaving', async () => {
    const s = new Scene()
    const [a, b, c] = [0, 3, 6].map((x) => box(s, x))
    const inner = group(s, a)
    const outer = s.group_nodes(new Uint8Array([1, 0]), new BigUint64Array([inner, b]))
    setHideRestOfModel(true)
    await open(s)
    enter(`group:${outer}`)
    expect(seen(0, 3, 6)).toEqual([SHOWN, SHOWN, GONE])
    enter(`group:${inner}`)
    expect(depth()).toBe(2)
    expect(seen(0, 3, 6)).toEqual([SHOWN, GONE, GONE])
    leave()
    expect(seen(0, 3, 6)).toEqual([SHOWN, SHOWN, GONE])
    expect(c).toBeDefined()
  })

  it('follows a setting change made in another window', async () => {
    const { scene: s, g } = grouped()
    await open(s)
    enter(`group:${g}`)
    const other = (value: string) => act(() => {
      localStorage.setItem('hew.settings.hideRestOfModel', value)
      window.dispatchEvent(new StorageEvent('storage', { key: 'hew.settings.hideRestOfModel', newValue: value }))
    })
    other('true')
    expect(seen(6)).toEqual([GONE])
    other('false')
    expect(seen(6)).toEqual([SHOWN])
  })

  it('follows a solid made outside the context, its undo and its redo', async () => {
    const { scene: s, c } = grouped()
    setHideRestOfModel(true)
    await open(s)
    enter(`object:${c}`)
    expect(props().activeContext).toEqual([{ kind: 'object', id: c }])
    act(() => { harness().drawBox([9, 0, 0], [10, 1, 0], 1) })
    expect(seen(9)).toEqual([GONE])
    act(() => { harness().undo() })
    expect(seen(9, 6)).toEqual([GONE, SHOWN])
    act(() => { harness().redo() })
    expect(seen(9, 6)).toEqual([GONE, SHOWN])
    expect(viewport().getEffectiveHiddenIds().objects).toHaveLength(3)
  })

  it('takes sibling copies, grouped or not, and no drag preview frame is left for them', async () => {
    const s = new Scene()
    const a = box(s, 0)
    await open(s)
    let made = { instance: '', component: '' }
    let nested = ''
    act(() => {
      made = harness().makeComponent([String(a)])
      harness().placeInstance(made.component, 3, 0, 0)
      nested = harness().placeInstance(made.component, 6, 0, 0)
    })
    act(() => { harness().groupNodes([{ kind: 'instance', id: nested }]) })
    enter(`instance:${made.instance}`)
    expect(scene.session_stack().length).toBe(1)
    expect(seen(0, 3, 6)).toEqual([SHOWN, SHOWN, SHOWN])
    expect(scene.session_sibling_frames().length).toBe(24)
    viewMenuHideRest()
    expect(seen(0, 3, 6)).toEqual([SHOWN, GONE, GONE])
    expect(scene.session_sibling_frames().length).toBe(0)
    leave()
    expect(seen(0, 3, 6)).toEqual([SHOWN, SHOWN, SHOWN])
  })
})

describe('Hide Rest: the linked-copy notice', () => {
  /** A copy entered, beside one scaled up, one at its own size and one scaled
   *  up that the person hid; with `nest`, the scaled one is inside another
   *  component. */
  async function watched(nest: boolean) {
    const s = new Scene()
    const a = box(s, 0)
    await open(s)
    let entered = ''
    act(() => {
      const made = harness().makeComponent([String(a)])
      entered = made.instance
      const scaled = BigInt(harness().placeInstance(made.component, 3, 0, 0))
      harness().placeInstance(made.component, 6, 0, 0)
      const hidden = BigInt(harness().placeInstance(made.component, 9, 0, 0))
      const twice = new Float64Array([2, 0, 0, 3, 0, 2, 0, 0, 0, 0, 2, 0])
      scene.transform_instance(scaled, twice)
      scene.transform_instance(hidden, twice)
      scene.set_node_user_hidden(2, hidden, true)
      if (nest) scene.make_component(new Uint8Array([2]), new BigUint64Array([scaled]))
      harness().load(Array.from(scene.save()))
    })
    return entered
  }

  it.each([[false], [true]])('counts the copies Hide Rest hides, not one the person hid (nested: %s)', async (nest) => {
    const entered = await watched(nest)
    enter(`instance:${entered}`)
    const before = watchedShape(scene, null)
    expect(before?.scaled).toBe(1)
    viewMenuHideRest()
    expect(scene.session_sibling_frames().length).toBe(0)
    const after = watchedShape(scene, null)
    expect([after?.others, after?.scaled]).toEqual([before!.others, 1])
  })
})

describe('Hide Rest: exceptions', () => {
  it('shows a node selected from a panel for as long as it is selected', async () => {
    const { scene: s, c, g } = grouped()
    setHideRestOfModel(true)
    await open(s)
    enter(`group:${g}`)
    select({ kind: 'object', id: c })
    expect(seen(6)).toEqual([SHOWN])
    select()
    expect(seen(6)).toEqual([GONE])
  })

  it('shows an isolation target outside the context, and keeps the rest hidden when isolation ends', async () => {
    const { scene: s, c, g } = grouped()
    const d = box(s, 9)
    setHideRestOfModel(true)
    await open(s)
    enter(`group:${g}`)
    act(() => { harness().isolate([{ kind: 'object', id: String(c) }]) })
    expect(seen(6, 9)).toEqual([SHOWN, GONE])
    fireEvent.keyDown(window, { key: 'Escape' })
    expect(viewport().getIsolation()).toBeNull()
    expect(depth()).toBe(1)
    expect(seen(0, 6, 9)).toEqual([SHOWN, GONE, GONE])
    expect(d).toBeDefined()
  })
})

describe('Hide Rest: what does not see it', () => {
  it('stays out of the base hidden set, the document flags and the unsaved mark', async () => {
    const { scene: s, c, g } = grouped()
    await open(s)
    enter(`group:${g}`)
    viewMenuHideRest()
    expect(viewport().getEffectiveHiddenIds().objects).toEqual([c])
    expect(viewport().getHiddenIds()).toEqual({ objects: [], instances: [] })
    expect(scene.node_user_hidden(OBJECT, c)).toBe(false)
    expect(within(screen.getByTestId('menu-bar')).queryByText(/^Edited/)).toBeNull()
  })

  it('a Scene saved while it is on hides nothing when applied', async () => {
    const { scene: s, g } = grouped()
    setHideRestOfModel(true)
    await open(s)
    enter(`group:${g}`)
    fireEvent.click(screen.getAllByRole('button', { name: 'Add Scene' })[0])
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Scene name' }), { key: 'Escape' })
    expect(seen(6)).toEqual([GONE])
    leave()
    setHideRestOfModel(false)
    fireEvent.click(screen.getAllByTestId('scene-row')[0])
    await waitFor(() => expect(seen(0, 3, 6)).toEqual([SHOWN, SHOWN, SHOWN]))
    expect(viewport().getHiddenIds()).toEqual({ objects: [], instances: [] })
  })

  it('a print pass draws the whole model and puts the screen back', async () => {
    const { scene: s, g } = grouped()
    await open(s)
    enter(`group:${g}`)
    viewMenuHideRest()
    const renderer = renderers()
    renderer.beginPrintPass({ style: 'shaded', restrictTo: null, includeGuides: true })
    const onPaper = [drawn(0), drawn(3), drawn(6)]
    renderer.endPrintPass()
    expect(onPaper).toEqual([true, true, true])
    expect(seen(0, 3, 6)).toEqual([SHOWN, SHOWN, GONE])
  })

  it('a print is sized to the whole model', async () => {
    const { scene: s, g } = grouped()
    await open(s)
    const extent = () => viewport().computePrintExtent([0, 0, -1], [0, 1, 0], { includeSketches: false, includeAnnotations: false, restrictTo: null })
    const whole = extent()
    enter(`group:${g}`)
    viewMenuHideRest()
    expect(seen(6)).toEqual([GONE])
    expect(extent()).toEqual(whole)
    expect(seen(6)).toEqual([GONE])
  })
})

describe('Hide Rest: Zoom Extents', () => {
  it('frames the context and the drawn lines left outside it, not the hidden solids', async () => {
    const s = new Scene()
    const a = box(s, 0)
    box(s, 100)
    const line = s.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    s.sketch_add_segment(line, 9, 0, 0, 10, 0, 0)
    const g = group(s, a)
    await open(s)
    enter(`group:${g}`)
    const targetX = () => {
      act(() => { harness().zoomExtents() })
      return harness().getCamera().target[0]
    }
    expect(targetX()).toBeCloseTo(50.5, 0)
    viewMenuHideRest()
    expect(targetX()).toBeCloseTo(5, 0)
  })
})

describe('Hide Rest: face closing (decision 9)', () => {
  /** Draws two rafters over the x = 3 end of the second box, as the Line tool
   *  does; they close a gable only against that box's top edge. Returns how
   *  many faces the second one closed. The first box is the open context. */
  async function gable(hideRest: boolean): Promise<number> {
    const s = new Scene()
    const [, c] = [3, 20].map((x) => box(s, x))
    setHideRestOfModel(hideRest)
    await open(s)
    enter(`object:${c}`)
    expect(props().activeContext).toEqual([{ kind: 'object', id: c }])
    let closed = -1
    const rafter = (n: number[], from: number[], to: number[]) => {
      const draft = scene.draft_begin_plane(from[0], from[1], from[2], n[0], n[1], n[2], 'Line')
      scene.draft_add_segment(draft, from[0], from[1], from[2], to[0], to[1], to[2])
      closed = (JSON.parse(scene.draft_end(draft)) as { faces_closed: unknown[] }).faces_closed.length
    }
    act(() => {
      rafter([1, 1, -1], [3, 0, 1], [3, 0.5, 1.5])
      rafter([1, 1, 1], [3, 0.5, 1.5], [3, 1, 1])
    })
    return closed
  }

  it('control: the gable closes against a box that is only dimmed', async () => {
    expect(await gable(false)).toBe(1)
  })

  it('a box hidden with the rest closes nothing', async () => {
    expect(await gable(true)).toBe(0)
  })
})
