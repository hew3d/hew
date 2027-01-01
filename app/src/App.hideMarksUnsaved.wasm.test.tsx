/**
 * Every hide and show leaves the document unsaved, since both the node flags
 * and the tag visibility are saved in the file. Applying a Scene does not.
 * Through the real App and Viewport over the real compiled kernel; only the
 * renderer is a stub. Each case opens a saved file, so it starts clean.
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

const OBJECT = 0
const GROUP = 1

function box(scene: Scene, x: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[x, 0], [x + 1, 0], [x + 1, 1], [x, 1]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

const props = () => held.props as ComponentProps<typeof Viewport>
const select = (...nodes: NodeRef[]) => act(() => { props().onSelectMany!(nodes, 'replace') })

/** Saves what `scene` holds and opens those bytes through the app's Open path. */
async function openSaved(scene: Scene): Promise<void> {
  const bytes = scene.save()
  held.scene = scene
  held.props = null
  render(<App />)
  await waitFor(() => expect(held.props).not.toBeNull())
  await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
  act(() => { window.__hew_test!.load(Array.from(bytes)) })
  expect(unsaved()).toBe(false)
}

/** Whether the menu bar says the document has unsaved changes. */
const unsaved = () => within(screen.getByTestId('menu-bar')).queryByText(/^Edited/) !== null

const row = (node: string) => document.querySelector(`[data-drop-target="${node}"]`) as HTMLElement
/** Whether the Outliner draws `node`'s own eye as hidden. */
const eyeShut = (node: string) => within(row(node)).queryByTitle('Show') !== null

function menu(name: string, item: RegExp): void {
  const bar = within(screen.getByTestId('menu-bar'))
  fireEvent.click(bar.getByText(name))
  fireEvent.mouseDown(bar.getByText(item))
}

function api(method: string, params: unknown): void {
  let reply: { error?: unknown } = {}
  act(() => { reply = window.__hew_test!.apiDispatch({ method, params }) })
  expect(reply.error).toBeUndefined()
}

/** The public id the API gives the scene's one solid. */
function apiObjectId(): string {
  let reply: { result?: unknown } = {}
  act(() => { reply = window.__hew_test!.apiDispatch({ method: 'hew.query.scene', params: {} }) })
  const id = /"(obj_[0-9a-z]+)"/.exec(JSON.stringify(reply.result))?.[1]
  expect(id).toBeDefined()
  return id!
}

/** Two boxes in a group; `hidden` picks what the saved file hides. */
function grouped(hidden: 'nothing' | 'group' | 'member') {
  const scene = new Scene()
  const a = box(scene, 0)
  const b = box(scene, 3)
  const group = scene.group_nodes(new Uint8Array([OBJECT, OBJECT]), new BigUint64Array([a, b]))
  if (hidden === 'group') scene.set_node_user_hidden(GROUP, group, true)
  if (hidden === 'member') scene.set_node_user_hidden(OBJECT, a, true)
  return { scene, a, b, group }
}

describe('the control for these cases', () => {
  it('an edit to an opened file shows as unsaved', async () => {
    const scene = new Scene()
    const a = box(scene, 0)
    await openSaved(scene)
    select({ kind: 'object', id: a })
    menu('Edit', /^(Delete|Erase)$/)
    expect(unsaved()).toBe(true)
  })
})

describe('hiding and showing marks the document unsaved', () => {
  it('the Outliner eye, hiding', async () => {
    const scene = new Scene()
    const a = box(scene, 0)
    await openSaved(scene)
    fireEvent.click(within(row(`object:${a}`)).getByTitle('Hide'))
    expect(eyeShut(`object:${a}`)).toBe(true)
    expect(unsaved()).toBe(true)
  })

  it('the Outliner eye, showing', async () => {
    const scene = new Scene()
    const a = box(scene, 0)
    scene.set_node_user_hidden(OBJECT, a, true)
    await openSaved(scene)
    fireEvent.click(within(row(`object:${a}`)).getByTitle('Show'))
    expect(eyeShut(`object:${a}`)).toBe(false)
    expect(unsaved()).toBe(true)
  })

  it('a group row, Hide all children', async () => {
    const { scene, a, group } = grouped('nothing')
    await openSaved(scene)
    select({ kind: 'object', id: a })
    fireEvent.click(within(row(`group:${group}`)).getAllByTitle('Hide all children')[0])
    expect(eyeShut(`object:${a}`)).toBe(true)
    expect(unsaved()).toBe(true)
  })

  it('a group row, Show all children', async () => {
    const { scene, a, group } = grouped('member')
    await openSaved(scene)
    select({ kind: 'object', id: a })
    fireEvent.click(within(row(`group:${group}`)).getAllByTitle('Show all children')[0])
    expect(eyeShut(`object:${a}`)).toBe(false)
    expect(unsaved()).toBe(true)
  })

  it('showing a row under a hidden group', async () => {
    const { scene, a, b, group } = grouped('group')
    await openSaved(scene)
    select({ kind: 'object', id: a })
    fireEvent.click(within(row(`object:${a}`)).getByTitle('Show'))
    expect([eyeShut(`group:${group}`), eyeShut(`object:${a}`), eyeShut(`object:${b}`)]).toEqual([false, false, true])
    expect(unsaved()).toBe(true)
  })

  it('the Tags panel eye', async () => {
    const scene = new Scene()
    const a = box(scene, 0)
    scene.add_node_tag(OBJECT, a, ['Roof'])
    scene.set_tag_hidden('Roof', false)
    await openSaved(scene)
    if (screen.queryByTitle('Hide tagged objects') === null) menu('View', /^Tags$/)
    fireEvent.click(screen.getByTitle('Hide tagged objects'))
    expect(screen.queryByTitle('Hide tagged objects')).toBeNull()
    expect(unsaved()).toBe(true)
  })

  it('the API, hew.view.hide', async () => {
    const scene = new Scene()
    const a = box(scene, 0)
    await openSaved(scene)
    api('hew.view.hide', { ids: [apiObjectId()] })
    expect(eyeShut(`object:${a}`)).toBe(true)
    expect(unsaved()).toBe(true)
  })

  it('the API, hew.view.show', async () => {
    const scene = new Scene()
    const a = box(scene, 0)
    scene.set_node_user_hidden(OBJECT, a, true)
    await openSaved(scene)
    api('hew.view.show', { ids: [apiObjectId()] })
    expect(eyeShut(`object:${a}`)).toBe(false)
    expect(unsaved()).toBe(true)
  })

  it('the API, hew.view.show_all', async () => {
    const scene = new Scene()
    const a = box(scene, 0)
    scene.set_node_user_hidden(OBJECT, a, true)
    await openSaved(scene)
    api('hew.view.show_all', {})
    expect(eyeShut(`object:${a}`)).toBe(false)
    expect(unsaved()).toBe(true)
  })

  it('the API, hew.tag.set_visible on a tag the file already has', async () => {
    const scene = new Scene()
    const a = box(scene, 0)
    scene.add_node_tag(OBJECT, a, ['Roof'])
    scene.set_tag_hidden('Roof', false)
    await openSaved(scene)
    api('hew.tag.set_visible', { path: ['Roof'], visible: false })
    expect(within(row(`object:${a}`)).queryByTitle('Hidden by the tag Roof. Show it in the Tags panel.')).not.toBeNull()
    expect(unsaved()).toBe(true)
  })
})

describe('a flag the app has to read from the kernel', () => {
  it('the API, hew.tag.create hiding a tag the file already has', async () => {
    const scene = new Scene()
    const a = box(scene, 0)
    scene.add_node_tag(OBJECT, a, ['Roof'])
    scene.set_tag_hidden('Roof', false)
    await openSaved(scene)
    api('hew.tag.create', { path: ['Roof'], hidden: true })
    expect(unsaved()).toBe(true)
  })

  it('Unhide All clearing a flag the app did not set', async () => {
    const scene = new Scene()
    const a = box(scene, 0)
    await openSaved(scene)
    // As Unlink leaves a hidden copy: flagged in the kernel, unknown to the app.
    scene.set_node_user_hidden(OBJECT, a, true)
    select({ kind: 'object', id: a })
    menu('Edit', /^Unhide All$/)
    expect(scene.node_user_hidden(OBJECT, a)).toBe(false)
    expect(unsaved()).toBe(true)
  })
})

describe('applying a Scene', () => {
  it('hides what the Scene hides and leaves the document saved', async () => {
    const scene = new Scene()
    const a = box(scene, 0)
    // A Scene that captured the box hidden, in a file that shows it.
    scene.set_node_user_hidden(OBJECT, a, true)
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
    await openSaved(scene)
    expect(eyeShut(`object:${a}`)).toBe(false)
    if (screen.queryByTestId('scene-row') === null) menu('View', /^Scenes$/)
    fireEvent.click(await screen.findByTestId('scene-row'))
    await waitFor(() => expect(eyeShut(`object:${a}`)).toBe(true))
    expect(unsaved()).toBe(false)
  })
})
