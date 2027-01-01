/**
 * The Rename command (docs/design/v16/working-in-a-model.md, decisions 22 to
 * 25) through the keyboard and the command palette of the real App and Viewport
 * over the real compiled kernel; only the renderer is a stub.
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
import { busyClass } from './busy/commandClass'
import { defaultKeymapBindings } from './keymap/keymap'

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

function box(scene: Scene, x: number): bigint {
  const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
  const c = [[x, 0], [x + 1, 0], [x + 1, 1], [x, 1]]
  for (let i = 0; i < 4; i++) {
    const [a, b] = [c[i], c[(i + 1) % 4]]
    scene.sketch_add_segment(sketch, a[0], a[1], 0, b[0], b[1], 0)
  }
  return scene.extrude_region(sketch, scene.sketch_regions(sketch)[0], 1)
}

function boxes(n: number) {
  const scene = new Scene()
  const ids = Array.from({ length: n }, (_, i) => box(scene, i * 3))
  return { scene, ids }
}

const obj = (id: bigint): NodeRef => ({ kind: 'object', id })
const inst = (id: bigint): NodeRef => ({ kind: 'instance', id })
const AFFINE = new Float64Array([1, 0, 0, 10, 0, 1, 0, 0, 0, 0, 1, 0])

const props = () => held.props as ComponentProps<typeof Viewport>
const select = (...nodes: NodeRef[]) => act(() => { props().onSelectMany!(nodes, 'replace') })

async function ready(): Promise<void> {
  await waitFor(() => expect(held.props).not.toBeNull())
  await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
}

async function openSaved(scene: Scene): Promise<void> {
  const bytes = scene.save()
  held.scene = scene
  held.props = null
  render(<App />)
  await ready()
  act(() => { window.__hew_test!.load(Array.from(bytes)) })
}

/** The tray collapsed and its Object Info section closed, before the app mounts. */
function closeTrayAndSection(): void {
  localStorage.setItem('hew.trayCollapsed', '1')
  localStorage.setItem(
    'hew.settings.trayLayout',
    JSON.stringify({ modelInfo: true, objectInfo: false, materials: false, tags: false, scenes: false }),
  )
}

const pressF2 = () => act(() => { fireEvent.keyDown(document.body, { key: 'F2' }) })

const plainName = () =>
  screen.queryByText('Name', { selector: 'div' })?.nextElementSibling as HTMLInputElement | null | undefined

const field = (label: 'Definition Name' | 'Instance Name') => screen.getByRole('textbox', { name: label }) as HTMLInputElement

/** `input` has the focus with all of its text selected. */
async function expectReady(input: () => HTMLInputElement | null | undefined): Promise<void> {
  await waitFor(() => {
    const el = input()
    expect(el).toBeTruthy()
    expect(document.activeElement).toBe(el)
    expect([el!.selectionStart, el!.selectionEnd]).toEqual([0, el!.value.length])
  })
}

const typing = () => document.activeElement instanceof HTMLInputElement

function inPalette<T>(use: (option: HTMLElement) => T): T {
  fireEvent.click(screen.getByRole('button', { name: 'Search tools, actions, help' }))
  const dialog = within(screen.getByRole('dialog', { name: 'Command palette' }))
  fireEvent.change(dialog.getByRole('textbox', { name: 'Search' }), { target: { value: 'Rename' } })
  const option = dialog.getAllByRole('option').find((o) => within(o).queryByText('Rename', { exact: true }) !== null)
  expect(option, 'the palette lists Rename').toBeDefined()
  const out = use(option!)
  if (screen.queryByRole('dialog', { name: 'Command palette' }) !== null) fireEvent.keyDown(window, { key: 'Escape' })
  return out
}

describe('the Rename command', () => {
  it('is bound to F2 and blocked while the document is held', () => {
    expect(defaultKeymapBindings()['edit-rename']).toEqual(['F2'])
    expect(busyClass('edit-rename')).toBe('blocked')
  })

  it('has no Edit menu item', async () => {
    const { scene } = boxes(1)
    await openSaved(scene)
    const bar = within(screen.getByTestId('menu-bar'))
    fireEvent.click(bar.getByText('Edit'))
    expect(bar.queryByText('Rename', { exact: true })).toBeNull()
  })
})

describe('F2 focuses the name field', () => {
  it('opens a collapsed tray and a closed section, and selects the text', async () => {
    closeTrayAndSection()
    const { scene, ids: [a] } = boxes(1)
    scene.set_node_name(OBJECT, a, 'Shelf')
    await openSaved(scene)
    select(obj(a))
    expect(plainName()).toBeFalsy()
    pressF2()
    await expectReady(plainName)
    expect(plainName()!.value).toBe('Shelf')
  })

  it('from the palette', async () => {
    closeTrayAndSection()
    const { scene, ids: [a] } = boxes(1)
    await openSaved(scene)
    select(obj(a))
    inPalette((o) => {
      expect(o.getAttribute('aria-disabled')).toBeNull()
      fireEvent.click(o)
    })
    await expectReady(plainName)
  })

  it('again after the field was left, and not by itself when the selection moves', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    await openSaved(scene)
    select(obj(a))
    pressF2()
    await expectReady(plainName)
    act(() => plainName()!.blur())
    pressF2()
    await expectReady(plainName)
    act(() => plainName()!.blur())
    select(obj(b))
    await act(() => new Promise<void>((r) => setTimeout(r, 20)))
    expect(typing()).toBe(false)
  })

  it('a group has its Name field', async () => {
    const { scene, ids } = boxes(2)
    const group = scene.group_nodes(new Uint8Array([OBJECT, OBJECT]), new BigUint64Array(ids))
    await openSaved(scene)
    select({ kind: 'group', id: group })
    pressF2()
    await expectReady(plainName)
  })

  it('a linked copy has its Name field', async () => {
    const { scene, ids: [a] } = boxes(1)
    scene.duplicate_selection_array(new Uint8Array([OBJECT]), new BigUint64Array([a]), AFFINE, 1, true)
    const copy = scene.instance_ids()[0]
    expect(scene.is_linked(copy), 'the case needs a linked copy').toBe(true)
    await openSaved(scene)
    select(inst(copy))
    pressF2()
    await expectReady(plainName)
  })

  it('an unlinked instance gets Definition Name', async () => {
    const { scene, ids: [a] } = boxes(1)
    const instance = scene.make_component(new Uint8Array([OBJECT]), new BigUint64Array([a]))
    expect(scene.is_linked(instance)).toBe(false)
    await openSaved(scene)
    select(inst(instance))
    pressF2()
    await expectReady(() => field('Definition Name'))
  })

  it('Instance Name when Definition Name alone is read-only', async () => {
    const { scene, ids: [a, b] } = boxes(2)
    const first = scene.make_component(new Uint8Array([OBJECT]), new BigUint64Array([a]))
    const second = scene.place_instance(scene.instance_def(first)!, AFFINE)
    const group = scene.group_nodes(new Uint8Array([2, OBJECT]), new BigUint64Array([second, b]))
    scene.set_nodes_locked(new Uint8Array([1]), new BigUint64Array([group]), true)
    await openSaved(scene)
    select(inst(first))
    await waitFor(() => expect(field('Definition Name').readOnly, 'the case needs a locked shape').toBe(true))
    expect(field('Instance Name').readOnly).toBe(false)
    pressF2()
    await expectReady(() => field('Instance Name'))
  })
})

type Case = [string, () => { scene: Scene; pick: () => void }]

const GREYED: Case[] = [
  ['nothing selected', () => ({ scene: boxes(1).scene, pick: () => {} })],
  ['two boxes selected', () => {
    const { scene, ids: [a, b] } = boxes(2)
    return { scene, pick: () => select(obj(a), obj(b)) }
  }],
  ['a box and a guide selected', () => {
    const { scene, ids: [a] } = boxes(1)
    const guide = scene.add_guide_line(0, 8, 0, 1, 0, 0)
    return { scene, pick: () => select(obj(a), { kind: 'guide', id: guide } as unknown as NodeRef) }
  }],
  ['a guide selected', () => {
    const scene = new Scene()
    const guide = scene.add_guide_line(0, 8, 0, 1, 0, 0)
    return { scene, pick: () => select({ kind: 'guide', id: guide } as unknown as NodeRef) }
  }],
  ['a drawn line selected', () => {
    const scene = new Scene()
    const sketch = scene.begin_sketch_on_plane(0, 0, 0, 0, 0, 1)
    scene.sketch_add_segment(sketch, 0, 5, 0, 1, 5, 0)
    return { scene, pick: () => select({ kind: 'sketch', id: sketch }) }
  }],
  ['a locked box selected', () => {
    const { scene, ids: [a] } = boxes(1)
    scene.set_nodes_locked(new Uint8Array([OBJECT]), new BigUint64Array([a]), true)
    return { scene, pick: () => select(obj(a)) }
  }],
]

describe('Rename is greyed', () => {
  it.each(GREYED)('with %s: the palette greys it and F2 does nothing', async (_name, make) => {
    closeTrayAndSection()
    const { scene, pick } = make()
    await openSaved(scene)
    pick()
    inPalette((o) => expect(o.getAttribute('aria-disabled')).toBe('true'))
    pressF2()
    await act(() => new Promise<void>((r) => setTimeout(r, 20)))
    expect(typing()).toBe(false)
    expect(screen.queryByText('Name', { selector: 'div' })).toBeNull()
    expect(screen.queryByRole('button', { name: 'Show tray' })).not.toBeNull()
  })

  describe('while a plugin holds the document', () => {
    afterEach(() => act(() => getBusy()?.cancel()))

    it('in the palette, and F2 opens nothing', async () => {
      closeTrayAndSection()
      const { scene, ids: [a] } = boxes(1)
      await openSaved(scene)
      select(obj(a))
      inPalette((o) => expect(o.getAttribute('aria-disabled')).toBeNull())
      act(() => { window.__hew_test!.beginCompound('Hold') })
      expect(getBusy()).not.toBeNull()
      inPalette((o) => expect(o.getAttribute('aria-disabled')).toBe('true'))
      pressF2()
      expect(typing()).toBe(false)
      expect(screen.queryByRole('button', { name: 'Show tray' })).not.toBeNull()
    })
  })
})
