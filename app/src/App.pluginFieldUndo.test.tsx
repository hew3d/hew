/**
 * The macOS native menu while a plugin window's text field has the keyboard:
 * Undo and Redo belong to the field, so both items are on (the field has
 * history the model knows nothing of) under their plain names, and they go
 * back to the model's state when the field loses the focus. App is mounted as
 * in App.busyNativeMenu.test.tsx, with the plugin host a stand-in that only
 * takes the start options.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, render, waitFor } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { getBusy } from './api/busyState'
import { setShowWelcome } from './settings/welcomeScreen'

vi.mock('./platform', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./platform')>()),
  isMac: true,
  isLinux: false,
  isWindows: false,
}))

/* eslint-disable @typescript-eslint/no-explicit-any */
const probe = vi.hoisted(() => {
  const state = {
    refused: [] as string[],
    scene: null as any,
    menu: null as any,
    welcome: null as any,
    /** Shell commands with an effect, as `command` or `command path`. */
    shell: [] as string[],
    listeners: new Map<string, (e: { payload: string }) => void>(),
    drop: null as null | ((e: { payload: any }) => void),
    close: null as null | ((e: { preventDefault(): void }) => Promise<void>),
    destroyed: 0,
    /** Every `sync_menu_state` push, in order. */
    pushes: [] as { checked: Record<string, boolean>; enabled: Record<string, boolean>; text: Record<string, string> }[],
    /** What the plugin host was started with. */
    host: null as null | { onSurfaceFieldFocus?: (focused: boolean) => void; onSurfaceControlFocus?: (focused: boolean) => void },
  }
  const EFFECTS =
    /^(pick_|write_|read_file$|open_|new_window$|focus_window|push_recent$|set_document_path$|library_write$|library_delete$|print_|clipboard_set$)/
  const invoke = async (cmd: string, args?: any): Promise<unknown> => {
    if (EFFECTS.test(cmd)) state.shell.push(args?.path === undefined ? cmd : `${cmd} ${args.path}`)
    switch (cmd) {
      case 'sync_menu_state':
        state.pushes.push(args)
        return undefined
      case 'get_recents':
      case 'list_windows':
      case 'plugin_list':
        return []
      case 'set_menu_accelerators':
        return Object.entries(args.accelerators).filter(([, a]) => a !== null).map(([id]) => id)
      case 'take_pending_open':
      case 'take_pending_recovery':
      case 'take_pending_window_open':
      case 'updater_available':
        return null
      case 'focus_window_with_path':
        return false
      default:
        return undefined
    }
  }
  // Both the mocked module and the real one (which forwards here) answer.
  Object.defineProperty(window, '__TAURI_INTERNALS__', {
    value: { invoke: (cmd: string, args?: any) => invoke(cmd, args), transformCallback: () => 0 },
    configurable: true,
  })
  return Object.assign(state, { invoke })
})

vi.mock('@tauri-apps/api/core', () => ({ invoke: probe.invoke }))
vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {}, emit: async () => {} }))
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({
    label: 'main',
    listen: async (name: string, handler: (e: { payload: string }) => void) => {
      probe.listeners.set(name, handler)
      return () => {}
    },
  }),
}))
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({
    onDragDropEvent: async (handler: (e: { payload: any }) => void) => {
      probe.drop = handler
      return () => {}
    },
  }),
}))
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    label: 'main',
    setTitle: async () => {},
    close: async () => {},
    destroy: async () => void probe.destroyed++,
    onFocusChanged: async () => () => {},
    onCloseRequested: async (handler: (e: { preventDefault(): void }) => Promise<void>) => {
      probe.close = handler
      return () => {}
    },
  }),
  getAllWindows: async () => [],
}))
vi.mock('@tauri-apps/plugin-dialog', () => ({ ask: async () => true }))
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: async () => {} }))
vi.mock('@tauri-apps/plugin-clipboard-manager', () => ({ readText: async () => '', writeText: async () => {} }))

vi.mock('./wasm/loader', () => ({
  loadKernel: async () => ({
    version,
    demo_mesh: vi.fn(),
    newScene: () => {
      const real = new Scene()
      probe.scene = new Proxy(real, {
        get(target, key) {
          const value: unknown = Reflect.get(target, key, target)
          if (typeof value !== 'function' || key === 'constructor' || typeof key !== 'string') return value
          return (...args: unknown[]) => {
            try {
              const out: unknown = value.apply(target, args)
              if (typeof out === 'string' && out.includes('"DocumentBusy"')) probe.refused.push(key)
              return out
            } catch (err) {
              const e = err as { name?: string; message?: string; code?: string }
              if (`${e?.name} ${e?.message} ${e?.code} ${String(err)}`.includes('DocumentBusy')) probe.refused.push(key)
              throw err
            }
          }
        },
      })
      return probe.scene
    },
  }),
}))

vi.mock('three', async (importOriginal) => {
  const actual = await importOriginal<typeof import('three')>()
  class StubRenderer {
    constructor() {
      const own: Record<string | symbol, unknown> = {
        domElement: document.createElement('canvas'),
        shadowMap: {},
        info: { render: {}, memory: {} },
        capabilities: { getMaxAnisotropy: () => 1, maxTextureSize: 4096 },
        getSize: (v: { set(x: number, y: number): unknown }) => v.set(800, 600),
        getDrawingBufferSize: (v: { set(x: number, y: number): unknown }) => v.set(800, 600),
        getPixelRatio: () => 1,
        getContext: () => null,
        getClearColor: (c: unknown) => c,
        getClearAlpha: () => 1,
        getRenderTarget: () => null,
      }
      return new Proxy(own, {
        get: (t, key) => {
          if (!(key in t) && key !== 'then') t[key] = () => {}
          return t[key]
        },
      })
    }
  }
  return { ...actual, WebGLRenderer: StubRenderer }
})

vi.mock('./preview', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./preview')>()
  return { ...actual, loaderEnabled: (id: string) => id === 'plugins' || actual.loaderEnabled(id) }
})
vi.mock('./preview/loaderRoots', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./preview/loaderRoots')>()),
  loadPluginHost: async () => (opts: object) => {
    probe.host = opts
    return () => {}
  },
  pluginsSide: null,
}))

import App from './App'

const settle = (ms = 60) => act(() => new Promise<void>((r) => setTimeout(r, ms)))

/** What the menu bar shows: the shell changes only the ids a push names, and
 * an item never named is enabled. */
function menuEnabled(ids: readonly string[]): Record<string, boolean> {
  const seen: Record<string, boolean> = {}
  for (const push of probe.pushes) Object.assign(seen, push.enabled)
  return Object.fromEntries(ids.map((id) => [id, seen[id] ?? true]))
}

async function app() {
  render(<App />)
  await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
  await waitFor(() => expect(probe.listeners.has('menu-action')).toBe(true))
  await settle(150)
  return window.__hew_test!
}

/** An App with one box, selected, so that some item conditions are true. */
async function withSelectedBox() {
  const h = await app()
  let box = ''
  act(() => void (box = h.drawBox([0, 0, 0], [1, 1, 0], 1)))
  act(() => h.selectObjects([box]))
  await settle(150)
  return h
}

async function hold(): Promise<number> {
  let token = 0
  act(() => void (token = window.__hew_test!.beginCompound('Hold')))
  expect(getBusy()).not.toBeNull()
  await settle(150)
  return token
}

beforeAll(async () => {
  const here = dirname(fileURLToPath(import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, './wasm/pkg/wasm_api_bg.wasm')) })
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  )
  Element.prototype.scrollIntoView = () => {}
})

beforeEach(() => {
  localStorage.clear()
  setShowWelcome(false)
  probe.refused.length = 0
  probe.shell.length = 0
  probe.pushes.length = 0
  probe.listeners.clear()
})

afterEach(() => {
  act(() => getBusy()?.cancel())
})

const UNDO_REDO = ['edit-undo', 'edit-redo']

function menuText(): Record<string, string> {
  const seen: Record<string, string> = {}
  for (const push of probe.pushes) Object.assign(seen, push.text)
  return seen
}

const menu = () => ({ enabled: menuEnabled(UNDO_REDO), text: menuText() })
const FIELD = { enabled: { 'edit-undo': true, 'edit-redo': true }, text: { 'edit-undo': 'Undo', 'edit-redo': 'Redo' } }

/** What a plugin host says of its windows' text fields. */
async function fieldFocus(focused: boolean) {
  await waitFor(() => expect(probe.host).not.toBeNull())
  act(() => probe.host!.onSurfaceFieldFocus?.(focused))
  await settle(150)
}

describe("Undo and Redo while a plugin window's text field has the focus", () => {
  it('are on with nothing to undo in the model, and off again when it leaves', async () => {
    await app()
    const before = menu()
    expect(before.enabled).toEqual({ 'edit-undo': false, 'edit-redo': false })
    await fieldFocus(true)
    expect(menu()).toEqual(FIELD)
    await fieldFocus(false)
    expect(menu()).toEqual(before)
  })

  it("drop the model's step names, which come back when it leaves", async () => {
    await withSelectedBox()
    const before = menu()
    expect(before.text['edit-undo']).not.toBe('Undo')
    await fieldFocus(true)
    expect(menu()).toEqual(FIELD)
    await fieldFocus(false)
    expect(menu()).toEqual(before)
  })

  it('stay on while a plugin holds the document: the field is not the document', async () => {
    await withSelectedBox()
    await fieldFocus(true)
    await hold()
    expect(menu()).toEqual(FIELD)
  })
})

/** What a plugin host says of its windows' controls. */
async function controlFocus(focused: boolean) {
  await waitFor(() => expect(probe.host).not.toBeNull())
  act(() => probe.host!.onSurfaceControlFocus?.(focused))
  await settle(150)
}

describe("Cut and Delete while a plugin window's control has the focus", () => {
  const items = () => menuEnabled(['edit-cut', 'edit-delete'])

  it('are off, and come back when it leaves', async () => {
    await withSelectedBox()
    expect(items()).toEqual({ 'edit-cut': true, 'edit-delete': true })
    await controlFocus(true)
    expect(items()).toEqual({ 'edit-cut': false, 'edit-delete': false })
    await controlFocus(false)
    expect(items()).toEqual({ 'edit-cut': true, 'edit-delete': true })
  })

  // A disabled item has no key equivalent, and Cmd+X in a text field needs it.
  it('leave Cut on with nothing selected in the model, before and after', async () => {
    await app()
    expect(items()).toEqual({ 'edit-cut': true, 'edit-delete': false })
    await controlFocus(true)
    expect(items()['edit-cut']).toBe(false)
    await controlFocus(false)
    expect(items()).toEqual({ 'edit-cut': true, 'edit-delete': false })
  })

  it('leave Cut on while a plugin holds the document and no control has the focus', async () => {
    await withSelectedBox()
    await controlFocus(true)
    await hold()
    expect(items()['edit-cut']).toBe(false)
    await controlFocus(false)
    expect(items()['edit-cut']).toBe(true)
  })
})
