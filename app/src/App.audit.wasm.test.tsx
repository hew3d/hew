/**
 * Audit tests: Outliner, menu and dialog edits, through the real App and the
 * real Viewport over the real compiled kernel. Only the renderer is a stub.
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
  localStorage.clear()
})

function box(scene: Scene, x: number, y = 0): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[x, y], [x + 1, y], [x + 1, y + 1], [x, y + 1]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

const props = () => held.props as ComponentProps<typeof Viewport>
const selected = () => (props().selectedIds as NodeRef[]).map((n) => `${n.kind}:${n.id}`)

async function open(scene: Scene): Promise<void> {
  held.scene = scene
  held.props = null
  render(<App />)
  await waitFor(() => expect(held.props).not.toBeNull())
}

const select = (...nodes: NodeRef[]) => act(() => { props().onSelectMany!(nodes, 'replace') })

/** Choose `item` from the menu bar's `menu`. */
function menu(name: string, item: RegExp): void {
  const bar = within(screen.getByTestId('menu-bar'))
  fireEvent.click(bar.getByText(name))
  fireEvent.mouseDown(bar.getByText(item))
}

/** The Outliner row for a node. */
const row = (node: string) => document.querySelector(`[data-drop-target="${node}"]`) as HTMLElement

describe('Place Copy', () => {
  // H3
  it('puts the copy beside the selected placement, turned the same way', async () => {
    const scene = new Scene()
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box(scene, 0)]))
    const [inst] = [...scene.instance_ids()]
    // A quarter turn, then far from the origin.
    scene.transform_selection(new Uint8Array([2]), new BigUint64Array([inst]), new BigUint64Array(0), new Float64Array([0, -1, 0, 10, 1, 0, 0, 20, 0, 0, 1, 0]))
    const source = Array.from(scene.instance_pose(inst)!)
    await open(scene)
    select({ kind: 'instance', id: inst })
    menu('Object', /^Place Copy$/)
    const made = [...scene.instance_ids()].filter((i) => i !== inst)
    expect(made).toHaveLength(1)
    const pose = Array.from(scene.instance_pose(made[0])!)
    expect([0, 1, 4, 5].map((i) => pose[i])).toEqual([0, 1, 4, 5].map((i) => source[i]))
    expect(Math.hypot(pose[3] - source[3], pose[7] - source[7])).toBeLessThan(1)
  })
})

describe('Place Copy of a tagged, grouped placement', () => {
  // H3
  it('keeps the tag and the group of the placement it copies', async () => {
    const scene = new Scene()
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box(scene, 0)]))
    const [inst] = [...scene.instance_ids()]
    scene.add_node_tag(2, inst, ['Roof'])
    const group = scene.group_nodes(new Uint8Array([2]), new BigUint64Array([inst]))
    await open(scene)
    select({ kind: 'instance', id: inst })
    menu('Object', /^Place Copy$/)
    const [made] = [...scene.instance_ids()].filter((i) => i !== inst)
    expect([...scene.node_tags(2, made)]).toEqual(['Roof'])
    expect(scene.node_parent(2, made)).toBe(group)
  })
})

describe('Explode', () => {
  // H9
  it('leaves every piece selected, nested components included', async () => {
    const scene = new Scene()
    scene.make_component(new Uint8Array([0]), new BigUint64Array([box(scene, 0)]))
    const [inner] = [...scene.instance_ids()]
    const loose = box(scene, 3)
    const outer = scene.make_component(new Uint8Array([2, 0]), new BigUint64Array([inner, loose]))
    await open(scene)
    select({ kind: 'instance', id: outer })
    menu('Object', /^Explode$/)
    const pieces = [
      ...[...scene.object_ids()].map((id) => ({ kind: 0, key: `object:${id}` })),
      ...[...scene.instance_ids()].map((id) => ({ kind: 2, key: `instance:${id}` })),
    ]
    const top = [...scene.top_level_nodes()].map((n) => `${n.kind}:${n.id}`)
    expect(top.length).toBe(2)
    expect(pieces.length).toBeGreaterThan(0)
    expect(selected().sort()).toEqual(top.sort())
  })
})

describe('Delete that fails', () => {
  // H13
  it('keeps what was not deleted selected', async () => {
    const scene = new Scene()
    const obj = box(scene, 0)
    await open(scene)
    select({ kind: 'object', id: obj })
    // Whatever the kernel's reason, the delete did not happen.
    const fail = () => { throw new Error('UnknownObject: refused') }
    const spy = vi.spyOn(scene, 'delete_node').mockImplementation(fail)
    menu('Edit', /^(Delete|Erase)$/)
    expect(spy).toHaveBeenCalled()
    expect([...scene.object_ids()]).toEqual([obj])
    expect(selected()).toEqual([`object:${obj}`])
  })
})

describe('Outliner eye', () => {
  // H5
  // H5: what Show does under a hidden group is undecided.
  it.fails('"Show" on a row hidden by its group shows it', async () => {
    const scene = new Scene()
    const obj = box(scene, 0)
    const group = scene.group_nodes(new Uint8Array([0]), new BigUint64Array([obj]))
    await open(scene)
    // Selecting the child opens its group's row.
    select({ kind: 'object', id: obj })
    fireEvent.click(within(row(`group:${group}`)).getAllByTitle('Hide').at(-1)!)
    fireEvent.click(within(row(`object:${obj}`)).getByTitle('Show'))
    expect(within(row(`object:${obj}`)).queryByTitle('Show')).toBeNull()
  })

  // H14
  // H14: what the eye does on a tag-hidden row is undecided.
  it.fails('reads hidden on a row whose tag is hidden', async () => {
    const scene = new Scene()
    const obj = box(scene, 0)
    scene.add_node_tag(0, obj, ['Roof'])
    await open(scene)
    select({ kind: 'object', id: obj })
    const id = obj
    // The Tags panel's own toggle hides the object's tag.
    menu('View', /^Tags$/)
    fireEvent.click(screen.getByTitle('Hide tagged objects'))
    expect(screen.getByTitle('Show tagged objects')).toBeInTheDocument()
    expect(row(`object:${id}`).textContent).toContain('○')
  })
})

describe('Make component name prompt', () => {
  // H20
  it('closes when Undo removes the copy it was asked about', async () => {
    const scene = new Scene()
    const wrapped = scene.wrap_linked(0, box(scene, 0))
    const pose = scene.instance_pose(wrapped)!
    pose[3] += 3
    const copy = scene.place_instance(scene.instance_def(wrapped)!, pose)
    await open(scene)
    select({ kind: 'instance', id: copy })
    menu('Object', /^Make Component/)
    const prompt = () => screen.queryByLabelText('Component name')
    expect(prompt()).not.toBeNull()
    menu('Edit', /^Undo/)
    expect([...scene.instance_ids()]).not.toContain(copy)
    expect(prompt()).toBeNull()
  })
})
