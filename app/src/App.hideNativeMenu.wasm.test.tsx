/**
 * Hide, Unhide Last and Unhide All in the macOS native menu
 * (docs/design/v16/working-in-a-model.md, decisions 12, 13, 14, 15 and 17):
 * the `enabled` map App sends to `sync_menu_state`, and the `menu-action`
 * events the shell sends back. App is mounted as the desktop shell over the
 * real kernel, with the Tauri APIs stubbed.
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
    pushes: [] as { checked: Record<string, boolean>; enabled: Record<string, boolean> }[],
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

import App from './App'


const settle = (ms = 150) => act(() => new Promise<void>((r) => setTimeout(r, ms)))

const IDS = ['edit-hide', 'edit-unhide-last', 'edit-unhide-all'] as const

/** What the menu bar shows: the shell changes only the ids a push names, and
 * an item never named is enabled. */
function items(): boolean[] {
  const seen: Record<string, boolean> = {}
  for (const push of probe.pushes) Object.assign(seen, push.enabled)
  return IDS.map((id) => seen[id] ?? true)
}

async function app() {
  render(<App />)
  await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
  await waitFor(() => expect(probe.listeners.has('menu-action')).toBe(true))
  await settle()
  return window.__hew_test!
}

async function choose(command: string) {
  act(() => probe.listeners.get('menu-action')!({ payload: command }))
  await settle()
}

async function select(ids: string[]) {
  act(() => window.__hew_test!.selectObjects(ids))
  await settle()
}

async function twoBoxes() {
  const h = await app()
  let a = ''
  let b = ''
  act(() => void (a = h.drawBox([0, 0, 0], [1, 1, 0], 1)))
  act(() => void (b = h.drawBox([3, 0, 0], [4, 1, 0], 1)))
  await settle()
  const hidden = () => [a, b].map((id) => h.isNodeHidden({ kind: 'object', id }))
  return { h, a, b, hidden }
}

beforeAll(async () => {
  const here = dirname(fileURLToPath(import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, './wasm/pkg/wasm_api_bg.wasm')) })
  vi.stubGlobal('ResizeObserver', class {
    observe() {}
    unobserve() {}
    disconnect() {}
  })
  Element.prototype.scrollIntoView = () => {}
})

beforeEach(() => {
  localStorage.clear()
  setShowWelcome(false)
  probe.pushes.length = 0
  probe.listeners.clear()
})

afterEach(() => {
  act(() => getBusy()?.cancel())
})

describe('the native Edit menu', () => {
  it('enables each item only when it can act', async () => {
    const { a, b } = await twoBoxes()
    await select([])
    expect(items()).toEqual([false, false, false])
    await select([a])
    expect(items()).toEqual([true, false, false])
    await choose('edit-hide')
    expect(items()).toEqual([false, true, true])
    await select([b])
    expect(items()).toEqual([true, true, true])
    await choose('edit-unhide-last')
    expect(items()).toEqual([true, false, false])
  })

  it('runs Hide, Unhide Last and Unhide All', async () => {
    const { a, b, hidden } = await twoBoxes()
    await select([a])
    await choose('edit-hide')
    expect(hidden()).toEqual([true, false])
    await choose('edit-unhide-last')
    expect(hidden()).toEqual([false, false])
    await select([a, b])
    await choose('edit-hide')
    expect(hidden()).toEqual([true, true])
    await choose('edit-unhide-all')
    expect(hidden()).toEqual([false, false])
  })

  it('a Hide that changes nothing leaves the last hidden set alone', async () => {
    const { a, hidden } = await twoBoxes()
    await select([a])
    await choose('edit-hide')
    // The hidden box, picked on purpose, and nothing else.
    await select([a])
    await choose('edit-hide')
    await select([])
    await choose('edit-hide')
    expect(hidden()).toEqual([true, false])
    await choose('edit-unhide-last')
    expect(hidden()).toEqual([false, false])
  })

  it('greys all three while a plugin holds the document, and none of them runs', async () => {
    const { h, a, b, hidden } = await twoBoxes()
    await select([a])
    await choose('edit-hide')
    await select([b])
    expect(items()).toEqual([true, true, true])
    let token = 0
    act(() => void (token = h.beginCompound('Hold')))
    await settle()
    expect(items()).toEqual([false, false, false])
    for (const command of IDS) await choose(command)
    expect(hidden()).toEqual([true, false])
    act(() => h.endCompound(token))
    await settle()
    expect(items()).toEqual([true, true, true])
  })
})
