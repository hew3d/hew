/**
 * The Outliner's eyes, and what hiding, Group and Explode do to a selection,
 * through the real App and the real Viewport over the real compiled kernel.
 * Only the renderer is a stub.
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
import { setCopiesLinked } from './settings/editing'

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

/** The command palette's row for `name`, after searching for `query`. */
function paletteRow(name: RegExp, query: string): HTMLElement {
  fireEvent.click(screen.getByRole('button', { name: 'Search tools, actions, help' }))
  const dialog = within(screen.getByRole('dialog', { name: 'Command palette' }))
  fireEvent.change(dialog.getByRole('textbox', { name: 'Search' }), { target: { value: query } })
  return dialog.getByRole('option', { name })
}

/** The Tags panel's eye for the one tag, opening the panel if it is shut. */
function hideTag(): void {
  if (screen.queryByTitle('Hide tagged objects') === null) menu('View', /^Tags$/)
  fireEvent.click(screen.getByTitle('Hide tagged objects'))
}

describe('the eye of a row hidden by its group', () => {
  it('shows only that row, two groups down', async () => {
    const scene = new Scene()
    const a = box(scene, 0)
    const b = box(scene, 3)
    const c = box(scene, 6)
    const inner = scene.group_nodes(new Uint8Array([0, 0]), new BigUint64Array([a, b]))
    const outer = scene.group_nodes(new Uint8Array([1, 0]), new BigUint64Array([inner, c]))
    await open(scene)
    select({ kind: 'object', id: a })
    fireEvent.click(within(row(`group:${outer}`)).getAllByTitle('Hide').at(-1)!)
    fireEvent.click(within(row(`object:${a}`)).getByTitle('Show'))
    const eye = (node: string) => within(row(node)).queryByTitle('Show') !== null
    expect([eye(`group:${outer}`), eye(`group:${inner}`), eye(`object:${a}`)]).toEqual([false, false, false])
    expect([eye(`object:${b}`), eye(`object:${c}`)]).toEqual([true, true])
  })
})

describe('the eye of a row hidden by a tag', () => {
  it('names the tag and takes no click, on the row and under its group', async () => {
    const scene = new Scene()
    const obj = box(scene, 0)
    const group = scene.group_nodes(new Uint8Array([0]), new BigUint64Array([obj]))
    scene.add_node_tag(1, group, ['Roof'])
    await open(scene)
    select({ kind: 'object', id: obj })
    hideTag()
    for (const node of [`group:${group}`, `object:${obj}`]) {
      const eye = within(row(node)).getByTitle('Hidden by the tag Roof. Show it in the Tags panel.')
      expect(eye).toBeDisabled()
      expect(eye.textContent).toBe('○')
    }
  })
})

describe('hiding what is selected', () => {
  it('deselects it at the eye, and a hidden row clicked on purpose still deletes', async () => {
    const scene = new Scene()
    const obj = box(scene, 0)
    const other = box(scene, 3)
    await open(scene)
    select({ kind: 'object', id: obj }, { kind: 'object', id: other })
    fireEvent.click(within(row(`object:${obj}`)).getByTitle('Hide'))
    expect(selected()).toEqual([`object:${other}`])
    select({ kind: 'object', id: obj })
    expect(selected()).toEqual([`object:${obj}`])
    menu('Edit', /^(Delete|Erase)$/)
    expect([...scene.object_ids()]).toEqual([other])
  })

  it('deselects it when its tag is hidden', async () => {
    const scene = new Scene()
    const obj = box(scene, 0)
    scene.add_node_tag(0, obj, ['Roof'])
    await open(scene)
    select({ kind: 'object', id: obj })
    hideTag()
    expect(selected()).toEqual([])
  })
})

describe('Group with a drawn shape selected', () => {
  it('groups the solids and says the shape was left out', async () => {
    const scene = new Scene()
    const a = box(scene, 0)
    const b = box(scene, 3)
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    scene.sketch_add_segment(sketch, 8, 0, 0, 9, 0, 0)
    await open(scene)
    select({ kind: 'object', id: a }, { kind: 'object', id: b }, { kind: 'sketch', id: sketch })
    menu('Object', /^Group/)
    const [group] = [...scene.group_ids()]
    expect(scene.group_members(group)).toHaveLength(2)
    expect([...scene.sketch_ids()]).toContain(sketch)
    expect(screen.getByText('The drawn lines and shapes were left out of the group.')).toBeInTheDocument()
  })
})

describe('Explode with a component and a plain solid selected', () => {
  it('explodes the component, leaves the solid and says so', async () => {
    const scene = new Scene()
    const comp = scene.make_component(new Uint8Array([0]), new BigUint64Array([box(scene, 0)]))
    const solid = box(scene, 3)
    await open(scene)
    select({ kind: 'instance', id: comp }, { kind: 'object', id: solid })
    menu('Object', /^Explode$/)
    expect([...scene.instance_ids()]).toEqual([])
    expect([...scene.object_ids()]).toContain(solid)
    expect(selected()).toContain(`object:${solid}`)
    expect(selected()).toHaveLength(2)
    expect(screen.getByText('Only the components were exploded. The rest of the selection was left as it was.')).toBeInTheDocument()
  })

  it('says it needs a component when only solids are selected', async () => {
    const scene = new Scene()
    const solid = box(scene, 0)
    await open(scene)
    select({ kind: 'object', id: solid })
    expect(paletteRow(/^Explode\s*(needs|close|Lock the|Break)/, 'Explode').textContent).toContain('needs a component')
  })
})

describe('Lock in the command palette with a component open', () => {
  it('is greyed and says to close the component', async () => {
    const scene = new Scene()
    const comp = scene.make_component(new Uint8Array([0]), new BigUint64Array([box(scene, 0)]))
    await open(scene)
    // The window takes a moment to be ready to open anything.
    await waitFor(() => {
      fireEvent.doubleClick(within(row(`instance:${comp}`)).getByTestId('outliner-row-label'))
      expect([...scene.object_ids()]).toHaveLength(1)
    })
    const [member] = [...scene.object_ids()]
    select({ kind: 'object', id: member })
    expect(paletteRow(/^Lock\s*(needs|close|Lock the|Break)/, 'Lock').textContent).toContain('close the component first')
  })
})

describe('Paste linked greyed in the command palette', () => {
  const pasteLinked = () => paletteRow(/^Paste linked/, 'Paste linked').textContent

  it('says Paste already links while copies are linked', async () => {
    await open(new Scene())
    expect(pasteLinked()).toContain('Paste already makes linked copies')
  })

  it('says nothing copied can be linked when copies are not linked', async () => {
    setCopiesLinked(false)
    await open(new Scene())
    expect(pasteLinked()).toContain('nothing copied can be linked')
  })
})
