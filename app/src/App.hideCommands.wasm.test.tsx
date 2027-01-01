/**
 * Edit ▸ Hide, Unhide Last and Unhide All (docs/design/v16/working-in-a-model.md,
 * decisions 12 to 17, 20 and 21), through the Edit menu, the command palette and
 * the Outliner of the real App and Viewport over the real compiled kernel; only
 * the renderer is a stub.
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
import { getBusy } from './api/busyState'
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

const OBJECT = 0
const GROUP = 1
const INSTANCE = 2

function box(scene: Scene, x: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[x, 0], [x + 1, 0], [x + 1, 1], [x, 1]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

/** A drawn line nothing is made of. */
function looseLine(scene: Scene): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  scene.sketch_add_segment(sketch, 0, 5, 0, 1, 5, 0)
  return sketch
}

/** `n` boxes in a fresh scene. */
function boxes(n: number) {
  const scene = new Scene()
  const ids = Array.from({ length: n }, (_, i) => box(scene, i * 3))
  return { scene, ids }
}

const obj = (id: bigint): NodeRef => ({ kind: 'object', id })

const props = () => held.props as ComponentProps<typeof Viewport>
const select = (...nodes: NodeRef[]) => act(() => { props().onSelectMany!(nodes, 'replace') })
const selected = () => (props().selectedIds as NodeRef[]).map((n) => `${n.kind}:${n.id}`)

async function ready(): Promise<void> {
  await waitFor(() => expect(held.props).not.toBeNull())
  await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
}

/** Saves what `scene` holds and opens those bytes through the app's Open path. */
async function openSaved(scene: Scene): Promise<void> {
  const bytes = scene.save()
  held.scene = scene
  held.props = null
  render(<App />)
  await ready()
  act(() => { window.__hew_test!.load(Array.from(bytes)) })
}

/** Whether the menu bar says the document has unsaved changes. */
const unsaved = () => within(screen.getByTestId('menu-bar')).queryByText(/^Edited/) !== null

const row = (node: string) => document.querySelector(`[data-drop-target="${node}"]`) as HTMLElement
/** Whether the Outliner draws `node`'s own eye as hidden. */
const eyeShut = (node: string) => within(row(node)).queryByTitle('Show') !== null
const shut = (...ids: bigint[]) => ids.map((id) => eyeShut(`object:${id}`))
const clickHideEye = (node: string) => fireEvent.click(within(row(node)).getAllByTitle('Hide').at(-1)!)
const clickShowEye = (node: string) => fireEvent.click(within(row(node)).getByTitle('Show'))

function menu(name: string, item: RegExp): void {
  const bar = within(screen.getByTestId('menu-bar'))
  fireEvent.click(bar.getByText(name))
  fireEvent.mouseDown(bar.getByText(item))
}

type Command = 'Hide' | 'Unhide Last' | 'Unhide All'

const editMenu = (command: Command) => menu('Edit', new RegExp(`^${command}$`))

/** Whether the Edit menu draws `command` greyed. The menu is closed again. */
function greyed(command: Command): boolean {
  const bar = within(screen.getByTestId('menu-bar'))
  // A greyed row keeps its menu open; a press elsewhere closes it, as a
  // real click on anything else would.
  fireEvent.mouseDown(document.body)
  fireEvent.click(bar.getByText('Edit'))
  const item = bar.getByText(new RegExp(`^${command}$`)).parentElement as HTMLElement
  const off = item.style.cursor === 'default'
  fireEvent.click(bar.getByText('Edit'))
  return off
}

/** Opens the palette, searches, and hands `use` the row named exactly `command`. */
function inPalette<T>(command: Command, use: (option: HTMLElement) => T): T {
  fireEvent.click(screen.getByRole('button', { name: 'Search tools, actions, help' }))
  const dialog = within(screen.getByRole('dialog', { name: 'Command palette' }))
  fireEvent.change(dialog.getByRole('textbox', { name: 'Search' }), { target: { value: command } })
  const option = dialog
    .getAllByRole('option')
    .find((o) => within(o).queryByText(command, { exact: true }) !== null)
  expect(option, `the palette lists ${command}`).toBeDefined()
  const out = use(option!)
  if (screen.queryByRole('dialog', { name: 'Command palette' }) !== null) fireEvent.keyDown(window, { key: 'Escape' })
  return out
}

function api(method: string, params: unknown): unknown {
  let reply: { error?: unknown; result?: unknown } = {}
  act(() => { reply = window.__hew_test!.apiDispatch({ method, params }) })
  expect(reply.error).toBeUndefined()
  return reply.result
}

/** The public ids the API gives the scene's solids, in the order it lists them. */
function apiObjectIds(): string[] {
  const text = JSON.stringify(api('hew.query.scene', {}))
  return [...new Set(text.match(/obj_[0-9a-z]+/g) ?? [])]
}

/** The public id of `node`, found by hiding it through the API and reading the eyes. */
function apiIdOf(id: bigint): string {
  for (const candidate of apiObjectIds()) {
    const was = eyeShut(`object:${id}`)
    api(was ? 'hew.view.show' : 'hew.view.hide', { ids: [candidate] })
    const found = eyeShut(`object:${id}`) !== was
    api(was ? 'hew.view.hide' : 'hew.view.show', { ids: [candidate] })
    if (found) return candidate
  }
  throw new Error(`no API id for object ${id}`)
}

describe('Edit ▸ Hide', () => {
  it('hides every selected node, marks the document unsaved, and deselects them', async () => {
    const { scene, ids: [a, b, c] } = boxes(3)
    await openSaved(scene)
    select(obj(a), obj(b))
    editMenu('Hide')
    expect(shut(a, b, c)).toEqual([true, true, false])
    expect(selected()).toEqual([])
    expect(unsaved()).toBe(true)
  })

  it('runs from the palette', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    await openSaved(scene)
    select(obj(a))
    inPalette('Hide', (o) => fireEvent.click(o))
    expect(shut(a, b)).toEqual([true, false])
  })

  it('hides a group and a component instance as nodes', async () => {
    const { scene, ids: [a, b, c] } = boxes(3)
    const group = scene.group_nodes(new Uint8Array([OBJECT, OBJECT]), new BigUint64Array([a, b]))
    const instance = scene.make_component(new Uint8Array([OBJECT]), new BigUint64Array([c]))
    await openSaved(scene)
    select({ kind: 'group', id: group }, { kind: 'instance', id: instance })
    editMenu('Hide')
    expect(scene.node_user_hidden(GROUP, group)).toBe(true)
    expect(scene.node_user_hidden(INSTANCE, instance)).toBe(true)
    // The group's members carry no flag of their own.
    expect(scene.node_user_hidden(OBJECT, a)).toBe(false)
  })

  it('hides a locked node like any other', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    scene.set_nodes_locked(new Uint8Array([OBJECT]), new BigUint64Array([a]), true)
    await openSaved(scene)
    select(obj(a), obj(b))
    expect(greyed('Hide')).toBe(false)
    editMenu('Hide')
    expect(shut(a, b)).toEqual([true, true])
  })

  it('leaves a selected guide and drawn line selected', async () => {
    const { scene, ids: [a] } = boxes(1)
    const line = looseLine(scene)
    const guide = scene.add_guide_line(0, 8, 0, 1, 0, 0)
    await openSaved(scene)
    act(() => { props().onSelectMany!([obj(a), { kind: 'sketch', id: line }, { kind: 'guide', id: guide }], 'replace') })
    expect(selected()).toContain(`sketch:${line}`)
    expect([...props().selectedGuides!]).toEqual([guide])
    editMenu('Hide')
    expect(shut(a)).toEqual([true])
    expect(selected()).toEqual([`sketch:${line}`])
    expect([...props().selectedGuides!]).toEqual([guide])
  })

  it('is greyed with nothing selected', async () => {
    const { scene } = boxes(1)
    await openSaved(scene)
    expect(greyed('Hide')).toBe(true)
  })

  it('is greyed with only a guide selected, and choosing it does nothing', async () => {
    const { scene, ids: [a] } = boxes(1)
    const guide = scene.add_guide_line(0, 8, 0, 1, 0, 0)
    await openSaved(scene)
    act(() => { props().onSelectMany!([{ kind: 'guide', id: guide }], 'replace') })
    expect(greyed('Hide')).toBe(true)
    editMenu('Hide')
    expect(shut(a)).toEqual([false])
    expect(unsaved()).toBe(false)
  })

  it('is greyed when every selected node is already hidden', async () => {
    const { scene, ids: [a] } = boxes(1)
    scene.set_node_user_hidden(OBJECT, a, true)
    await openSaved(scene)
    select(obj(a))
    expect(selected()).toEqual([`object:${a}`])
    expect(greyed('Hide')).toBe(true)
  })

  it('stays out of undo history', async () => {
    const { scene, ids: [a] } = boxes(1)
    await openSaved(scene)
    const depth = scene.undo_depth()
    select(obj(a))
    editMenu('Hide')
    expect(shut(a)).toEqual([true])
    expect(scene.undo_depth()).toBe(depth)
  })
})

describe('nodes inside a component definition', () => {
  it('Unhide All takes a hidden member group and an object inside it', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    const inner = scene.group_nodes(new Uint8Array([OBJECT, OBJECT]), new BigUint64Array([a, b]))
    scene.make_component(new Uint8Array([GROUP]), new BigUint64Array([inner]))
    scene.set_node_user_hidden(GROUP, inner, true)
    scene.set_node_user_hidden(OBJECT, a, true)
    await openSaved(scene)
    expect(greyed('Unhide All')).toBe(false)
    editMenu('Unhide All')
    expect(scene.node_user_hidden(GROUP, inner)).toBe(false)
    expect(scene.node_user_hidden(OBJECT, a)).toBe(false)
  })
})

describe('Edit ▸ Unhide Last', () => {
  it('brings back what Hide took, then greys', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    await openSaved(scene)
    expect(greyed('Unhide Last')).toBe(true)
    select(obj(a), obj(b))
    editMenu('Hide')
    expect(greyed('Unhide Last')).toBe(false)
    editMenu('Unhide Last')
    expect(shut(a, b)).toEqual([false, false])
    expect(greyed('Unhide Last')).toBe(true)
  })

  it('runs from the palette', async () => {
    const { scene, ids: [a] } = boxes(1)
    await openSaved(scene)
    select(obj(a))
    editMenu('Hide')
    inPalette('Unhide Last', (o) => fireEvent.click(o))
    expect(shut(a)).toEqual([false])
  })

  it('takes only the most recent Hide', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    await openSaved(scene)
    select(obj(a))
    editMenu('Hide')
    select(obj(b))
    editMenu('Hide')
    editMenu('Unhide Last')
    expect(shut(a, b)).toEqual([true, false])
    expect(greyed('Unhide Last')).toBe(true)
  })

  it('remembers only the nodes Hide changed', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    scene.set_node_user_hidden(OBJECT, a, true)
    await openSaved(scene)
    select(obj(a), obj(b))
    editMenu('Hide')
    editMenu('Unhide Last')
    expect(shut(a, b)).toEqual([true, false])
  })

  it('forgets the nodes it has acted on', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    await openSaved(scene)
    const aId = apiIdOf(a)
    select(obj(a), obj(b))
    editMenu('Hide')
    clickShowEye(`object:${a}`)
    editMenu('Unhide Last')
    expect(shut(a, b)).toEqual([false, false])
    api('hew.view.hide', { ids: [aId] })
    expect(greyed('Unhide Last')).toBe(true)
  })

  it('is greyed once the remembered nodes are shown by the eye', async () => {
    const { scene, ids: [a] } = boxes(1)
    await openSaved(scene)
    select(obj(a))
    editMenu('Hide')
    clickShowEye(`object:${a}`)
    expect(greyed('Unhide Last')).toBe(true)
  })

  it('acts on the ones that still exist, and leaves a deleted one alone', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    await openSaved(scene)
    select(obj(a), obj(b))
    editMenu('Hide')
    select(obj(a))
    menu('Edit', /^(Delete|Erase)$/)
    expect(row(`object:${a}`)).toBeNull()
    expect(greyed('Unhide Last')).toBe(false)
    editMenu('Unhide Last')
    expect(shut(b)).toEqual([false])
    menu('Edit', /^Undo/)
    expect(shut(a)).toEqual([true])
  })

  it('is greyed when the only remembered node is deleted', async () => {
    const { scene, ids: [a] } = boxes(1)
    await openSaved(scene)
    select(obj(a))
    editMenu('Hide')
    select(obj(a))
    menu('Edit', /^(Delete|Erase)$/)
    expect(greyed('Unhide Last')).toBe(true)
  })

  it('is greyed once the creation of the remembered node is undone', async () => {
    const { scene } = boxes(1)
    await openSaved(scene)
    let drawn = ''
    act(() => { drawn = window.__hew_test!.drawBox([5, 0, 0], [6, 1, 0], 1) })
    select(obj(BigInt(drawn)))
    editMenu('Hide')
    expect(greyed('Unhide Last')).toBe(false)
    menu('Edit', /^Undo/)
    expect(row(`object:${drawn}`)).toBeNull()
    expect(greyed('Unhide Last')).toBe(true)
  })

  it('keeps its memory across entering a group', async () => {
    const { scene, ids: [a, b, c] } = boxes(3)
    const group = scene.group_nodes(new Uint8Array([OBJECT, OBJECT]), new BigUint64Array([a, b]))
    await openSaved(scene)
    select(obj(c))
    editMenu('Hide')
    act(() => { props().onEnterContext!({ kind: 'group', id: group }) })
    expect(props().activeContext).toHaveLength(1)
    expect(greyed('Unhide Last')).toBe(false)
    editMenu('Unhide Last')
    expect(shut(c)).toEqual([false])
  })
})

describe('what replaces the last hidden set', () => {
  it('the Outliner eye, hiding', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    await openSaved(scene)
    select(obj(a))
    editMenu('Hide')
    clickHideEye(`object:${b}`)
    editMenu('Unhide Last')
    expect(shut(a, b)).toEqual([true, false])
  })

  it('the Outliner eye alone is remembered', async () => {
    const { scene, ids: [a] } = boxes(1)
    await openSaved(scene)
    clickHideEye(`object:${a}`)
    editMenu('Unhide Last')
    expect(shut(a)).toEqual([false])
  })

  it('a group row, Hide all children', async () => {
    const { scene, ids: [a, b, c] } = boxes(3)
    const group = scene.group_nodes(new Uint8Array([OBJECT, OBJECT]), new BigUint64Array([a, b]))
    await openSaved(scene)
    select(obj(c))
    editMenu('Hide')
    select(obj(a))
    fireEvent.click(within(row(`group:${group}`)).getAllByTitle('Hide all children')[0])
    expect(shut(a, b)).toEqual([true, true])
    editMenu('Unhide Last')
    expect(shut(a, b, c)).toEqual([false, false, true])
  })
})

describe('what leaves the last hidden set alone', () => {
  it('showing another node with the eye', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    scene.set_node_user_hidden(OBJECT, b, true)
    await openSaved(scene)
    select(obj(a))
    editMenu('Hide')
    clickShowEye(`object:${b}`)
    editMenu('Unhide Last')
    expect(shut(a, b)).toEqual([false, false])
  })

  it('a group row, Show all children', async () => {
    const { scene, ids: [a, b, c] } = boxes(3)
    const group = scene.group_nodes(new Uint8Array([OBJECT, OBJECT]), new BigUint64Array([a, b]))
    scene.set_node_user_hidden(OBJECT, a, true)
    await openSaved(scene)
    select(obj(c))
    editMenu('Hide')
    select(obj(a))
    fireEvent.click(within(row(`group:${group}`)).getAllByTitle('Show all children')[0])
    editMenu('Unhide Last')
    expect(shut(c)).toEqual([false])
  })

  it('the flags set while showing a row under a hidden group', async () => {
    const { scene, ids: [a, b, c] } = boxes(3)
    const group = scene.group_nodes(new Uint8Array([OBJECT, OBJECT]), new BigUint64Array([a, b]))
    scene.set_node_user_hidden(GROUP, group, true)
    await openSaved(scene)
    select(obj(c))
    editMenu('Hide')
    select(obj(a))
    clickShowEye(`object:${a}`)
    expect(shut(a, b)).toEqual([false, true])
    editMenu('Unhide Last')
    expect(shut(a, b, c)).toEqual([false, true, false])
  })

  it('a hide made by the API', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    await openSaved(scene)
    const bId = apiIdOf(b)
    select(obj(a))
    editMenu('Hide')
    api('hew.view.hide', { ids: [bId] })
    editMenu('Unhide Last')
    expect(shut(a, b)).toEqual([false, true])
  })

  it('a hide made by the API, with nothing remembered', async () => {
    const { scene, ids: [a] } = boxes(1)
    await openSaved(scene)
    api('hew.view.hide', { ids: [apiIdOf(a)] })
    expect(greyed('Unhide Last')).toBe(true)
  })

  it('applying a Scene that hides more', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    // A Scene that captured both boxes hidden, in a file that shows them.
    scene.set_node_user_hidden(OBJECT, a, true)
    scene.set_node_user_hidden(OBJECT, b, true)
    const conn = scene.api_connection_open()
    let id = 0
    for (const [method, params] of [
      ['hew.meta.hello', { protocol: 1 }],
      ['hew.doc.attach', {}],
      ['hew.scenes.add', { name: 'Closed' }],
    ] as const) {
      scene.api_dispatch(conn, JSON.stringify({ jsonrpc: '2.0', id: ++id, method, params }))
    }
    scene.api_connection_close(conn)
    scene.set_node_user_hidden(OBJECT, a, false)
    scene.set_node_user_hidden(OBJECT, b, false)
    await openSaved(scene)
    select(obj(a))
    editMenu('Hide')
    if (screen.queryByTestId('scene-row') === null) menu('View', /^Scenes$/)
    fireEvent.click(await screen.findByTestId('scene-row'))
    await waitFor(() => expect(shut(a, b)).toEqual([true, true]))
    editMenu('Unhide Last')
    expect(shut(a, b)).toEqual([false, true])
  })
})

describe('the last hidden set is forgotten when the document is replaced', () => {
  it('on opening a file, even one holding the same nodes hidden', async () => {
    const { scene, ids: [a] } = boxes(1)
    await openSaved(scene)
    select(obj(a))
    editMenu('Hide')
    const bytes = scene.save()
    act(() => { window.__hew_test!.load(Array.from(bytes)) })
    expect(shut(a)).toEqual([true])
    expect(greyed('Unhide Last')).toBe(true)
  })

  it('on Revert to Saved', async () => {
    const { scene, ids: [a] } = boxes(1)
    const shown = scene.save()
    scene.set_node_user_hidden(OBJECT, a, true)
    const hidden = scene.save()
    scene.set_node_user_hidden(OBJECT, a, false)
    // What the file on disk holds, which Revert reads again.
    let disk = shown
    const handle = {
      name: 'model.hew',
      getFile: async () => ({ name: 'model.hew', arrayBuffer: async () => disk.slice().buffer }),
      queryPermission: async () => 'granted',
      createWritable: async () => ({ write: async () => {}, close: async () => {} }),
    }
    vi.stubGlobal('showSaveFilePicker', async () => handle)
    vi.stubGlobal('showOpenFilePicker', async () => [handle])
    held.scene = scene
    held.props = null
    render(<App />)
    await ready()
    menu('File', /^Open…$/)
    await waitFor(() => expect(row(`object:${a}`)).not.toBeNull())
    select(obj(a))
    editMenu('Hide')
    expect(greyed('Unhide Last')).toBe(false)
    disk = hidden
    menu('File', /^Revert to Saved$/)
    fireEvent.click(screen.getByRole('button', { name: 'Revert' }))
    await waitFor(() => expect(unsaved()).toBe(false))
    expect(shut(a)).toEqual([true])
    expect(greyed('Unhide Last')).toBe(true)
  })

  it('on New, even when the new document reuses a handle', async () => {
    held.scene = new Scene()
    held.props = null
    render(<App />)
    await ready()
    const draw = () => {
      let id = ''
      act(() => { id = window.__hew_test!.drawBox([0, 0, 0], [1, 1, 0], 1) })
      return BigInt(id)
    }
    const first = draw()
    select(obj(first))
    editMenu('Hide')
    menu('File', /^New$/)
    fireEvent.click(await screen.findByRole('button', { name: /^Don.t Save$/ }))
    await waitFor(() => expect(row(`object:${first}`)).toBeNull())
    const second = draw()
    expect(second, 'the case needs the new box to take the old handle').toBe(first)
    api('hew.view.hide', { ids: apiObjectIds() })
    expect(shut(second)).toEqual([true])
    expect(greyed('Unhide Last')).toBe(true)
  })
})

describe('Edit ▸ Unhide All', () => {
  it('shows everything hidden, however it was hidden, and then greys', async () => {
    const { scene, ids: [a, b, c] } = boxes(3)
    scene.set_node_user_hidden(OBJECT, a, true)
    await openSaved(scene)
    clickHideEye(`object:${b}`)
    select(obj(c))
    editMenu('Hide')
    editMenu('Unhide All')
    expect(shut(a, b, c)).toEqual([false, false, false])
    expect(greyed('Unhide All')).toBe(true)
    expect(greyed('Unhide Last')).toBe(true)
    expect(unsaved()).toBe(true)
  })

  it('runs from the palette', async () => {
    const { scene, ids: [a] } = boxes(1)
    scene.set_node_user_hidden(OBJECT, a, true)
    await openSaved(scene)
    inPalette('Unhide All', (o) => fireEvent.click(o))
    expect(shut(a)).toEqual([false])
  })

  it('is greyed with nothing hidden', async () => {
    const { scene } = boxes(1)
    await openSaved(scene)
    expect(greyed('Unhide All')).toBe(true)
  })

  it('reaches outside the open group', async () => {
    const { scene, ids: [a, b, c] } = boxes(3)
    const group = scene.group_nodes(new Uint8Array([OBJECT, OBJECT]), new BigUint64Array([a, b]))
    scene.set_node_user_hidden(OBJECT, a, true)
    scene.set_node_user_hidden(OBJECT, c, true)
    await openSaved(scene)
    act(() => { props().onEnterContext!({ kind: 'group', id: group }) })
    expect(props().activeContext).toHaveLength(1)
    editMenu('Unhide All')
    expect(scene.node_user_hidden(OBJECT, a)).toBe(false)
    expect(scene.node_user_hidden(OBJECT, c)).toBe(false)
  })

  it('shows a hidden part inside a component', async () => {
    const { scene, ids: [a] } = boxes(1)
    scene.make_component(new Uint8Array([OBJECT]), new BigUint64Array([a]))
    scene.set_node_user_hidden(OBJECT, a, true)
    expect([...scene.user_hidden_ids()]).toEqual([a])
    await openSaved(scene)
    expect(greyed('Unhide All')).toBe(false)
    editMenu('Unhide All')
    expect(scene.node_user_hidden(OBJECT, a)).toBe(false)
  })

  it('leaves hidden tags alone', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    scene.add_node_tag(OBJECT, a, ['Roof'])
    scene.set_tag_hidden('Roof', true)
    scene.set_node_user_hidden(OBJECT, a, true)
    scene.set_node_user_hidden(OBJECT, b, true)
    await openSaved(scene)
    const byTag = () => within(row(`object:${a}`)).queryByTitle('Hidden by the tag Roof. Show it in the Tags panel.')
    editMenu('Unhide All')
    expect([scene.node_user_hidden(OBJECT, a), scene.node_user_hidden(OBJECT, b)]).toEqual([false, false])
    expect(byTag()).not.toBeNull()
  })

  it('is greyed when only a tag hides something', async () => {
    const { scene, ids: [a] } = boxes(1)
    scene.add_node_tag(OBJECT, a, ['Roof'])
    scene.set_tag_hidden('Roof', true)
    await openSaved(scene)
    expect(greyed('Unhide All')).toBe(true)
  })

  it('is greyed when the only hidden node has been deleted', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    scene.set_node_user_hidden(OBJECT, a, true)
    await openSaved(scene)
    expect(greyed('Unhide All')).toBe(false)
    select(obj(a))
    menu('Edit', /^(Delete|Erase)$/)
    expect(row(`object:${a}`)).toBeNull()
    expect(row(`object:${b}`)).not.toBeNull()
    // The kernel still lists the deleted box as hidden.
    expect([...scene.user_hidden_ids()]).toContain(a)
    expect(greyed('Unhide All')).toBe(true)
  })

  it('clears the live ones only, so a deleted node comes back hidden', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    scene.set_node_user_hidden(OBJECT, a, true)
    scene.set_node_user_hidden(OBJECT, b, true)
    await openSaved(scene)
    select(obj(a))
    menu('Edit', /^(Delete|Erase)$/)
    editMenu('Unhide All')
    expect(shut(b)).toEqual([false])
    menu('Edit', /^Undo/)
    expect(shut(a)).toEqual([true])
  })
})

describe('the palette says why a command is greyed', () => {
  it.each([
    ['Hide', 'needs an object, group or component'],
    ['Unhide Last', 'nothing was hidden lately'],
    ['Unhide All', 'nothing is hidden'],
  ] as const)('%s: %s', async (command, reason) => {
    const { scene } = boxes(1)
    await openSaved(scene)
    inPalette(command, (o) => {
      expect(o.getAttribute('aria-disabled')).toBe('true')
      expect(within(o).queryByText(reason, { exact: true })).not.toBeNull()
    })
  })

  it('none of them is greyed when it can act', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    await openSaved(scene)
    select(obj(a))
    editMenu('Hide')
    select(obj(b))
    for (const command of ['Hide', 'Unhide Last', 'Unhide All'] as const) {
      inPalette(command, (o) => expect(o.getAttribute('aria-disabled')).toBeNull())
    }
  })
})

describe('while a plugin holds the document', () => {
  afterEach(() => act(() => getBusy()?.cancel()))

  it('greys all three in the menu and the palette, and none of them runs', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    await openSaved(scene)
    select(obj(a))
    editMenu('Hide')
    select(obj(b))
    for (const command of ['Hide', 'Unhide Last', 'Unhide All'] as const) expect(greyed(command)).toBe(false)
    act(() => { window.__hew_test!.beginCompound('Hold') })
    expect(getBusy()).not.toBeNull()
    for (const command of ['Hide', 'Unhide Last', 'Unhide All'] as const) {
      expect(greyed(command), command).toBe(true)
      editMenu(command)
      inPalette(command, (o) => {
        expect(o.getAttribute('aria-disabled')).toBe('true')
        fireEvent.click(o)
      })
    }
    expect([scene.node_user_hidden(OBJECT, a), scene.node_user_hidden(OBJECT, b)]).toEqual([true, false])
  })
})
