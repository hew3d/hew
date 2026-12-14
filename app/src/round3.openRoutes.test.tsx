/**
 * Fix-round 3, findings FA-1 and FA-2: a hold that begins while an open is
 * waiting on the shell (the focus check, the file read, a library note) must
 * be caught before the load, so the person gets the pulse and not a
 * DocumentBusy refusal toast. Same harness as App.busyFloorTauri.test.tsx.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { getBusy, getBusyPulse } from './api/busyState'
import { setShowWelcome } from './settings/welcomeScreen'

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
    fileBytes: new Uint8Array() as Uint8Array,
    itemBytes: new Uint8Array() as Uint8Array,
    /** The cold-start path, handed out when a test releases it. */
    pendingOpen: Promise.resolve<string | null>(null),
    /** Commands that wait for a test to release them. */
    gates: new Map<string, Promise<void>>(),
    picked: null as string | null,
  }
  const EFFECTS =
    /^(pick_|write_|read_file$|open_|new_window$|focus_window|push_recent$|set_document_path$|library_write$|library_delete$|print_|clipboard_set$)/
  const invoke = async (cmd: string, args?: any): Promise<unknown> => {
    const gate = state.gates.get(cmd)
    if (EFFECTS.test(cmd)) state.shell.push(args?.path === undefined ? cmd : `${cmd} ${args.path}`)
    if (gate !== undefined) await gate
    switch (cmd) {
      case 'pick_open_path':
        return state.picked
      case 'get_recents':
      case 'list_windows':
      case 'plugin_list':
        return []
      case 'take_pending_open':
        return state.pendingOpen
      case 'take_pending_recovery':
      case 'take_pending_window_open':
      case 'updater_available':
        return null
      case 'focus_window_with_path':
        return false
      case 'read_file':
        return state.fileBytes.slice().buffer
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

vi.mock('./panels/MenuBar', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/MenuBar')>()
  const { createElement } = await import('react')
  return { ...actual, MenuBar: (p: any) => ((probe.menu = p), createElement(actual.MenuBar, p)) }
})
vi.mock('./panels/WelcomeScreen', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./panels/WelcomeScreen')>()
  const { createElement } = await import('react')
  return { ...actual, WelcomeScreen: (p: any) => ((probe.welcome = p), createElement(actual.WelcomeScreen, p)) }
})
vi.mock('./viewport/Viewport', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./viewport/Viewport')>()
  const { createElement } = await import('react')
  return {
    ...actual,
    default: (p: any) =>
      createElement('div', { 'data-testid': 'vp-host', style: { display: 'contents' } }, createElement(actual.default, p)),
  }
})
vi.mock('./io/libraryStore', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./io/libraryStore')>()
  const store = {
    available: () => true,
    folderInfo: async () => ({ path: '/lib' }),
    chooseFolder: async () => null,
    list: async () => [{ fileName: 'Materials/Oak.hew', size: probe.itemBytes.length, mtimeMs: 0 }],
    read: async () => {
      probe.shell.push('library_read')
      return probe.itemBytes
    },
    write: async () => void probe.shell.push('library_write'),
    remove: async () => {},
    readThumbnail: async () => null,
    writeThumbnail: async () => {},
    reveal: async () => {},
    itemPath: async () => '/lib/Materials/Oak.hew',
    nameForPath: async () => null,
    capabilities: () => ({ canReveal: true, canChooseFolder: true, canDownload: false }),
    readSources: async () => null,
    writeSources: async () => {},
    readSourceCache: async () => null,
    writeSourceCache: async () => {},
    removeSourceCache: async () => {},
    subscribe: () => () => {},
    subscribeSources: () => () => {},
    editingNames: async () => [],
    registerEdit: async () => {},
    unregisterEdit: async () => {},
  }
  return { ...actual, libraryStore: () => store }
})

import App from './App'

const ITEM_ID = '22222222-2222-4222-8222-222222222222'
const settle = (ms = 60) => act(() => new Promise<void>((r) => setTimeout(r, ms)))

/** A fresh App, its listeners registered and the kernel ready. */
async function app() {
  render(<App />)
  await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
  await waitFor(() => {
    expect(probe.listeners.has('menu-open-path')).toBe(true)
    expect(probe.listeners.has('menu-action')).toBe(true)
    expect(probe.drop).not.toBeNull()
    expect(probe.close).not.toBeNull()
  })
  await settle()
  return window.__hew_test!
}

/** Opens the harness compound and forgets the shell calls made so far. */
async function hold(): Promise<number> {
  let token = 0
  act(() => {
    token = window.__hew_test!.beginCompound('Hold')
  })
  expect(getBusy()).not.toBeNull()
  await settle()
  expect(probe.refused).toEqual([])
  probe.shell.length = 0
  return token
}

/** An App with a box drawn, so the window is not one an open may reuse. */
async function heldDirtyApp() {
  const h = await app()
  act(() => void h.drawBox([0, 0, 0], [1, 1, 0], 1))
  await settle()
  const token = await hold()
  return { h, token }
}

const release = async (token: number) => {
  act(() => window.__hew_test!.endCompound(token))
  await settle(150)
}
const cancel = async () => {
  act(() => getBusy()!.cancel())
  await settle(150)
}

const outsideOpen = (path: string) => act(() => void probe.listeners.get('menu-open-path')!({ payload: path }))
const opens = () => probe.shell.filter((c) => c.startsWith('open_in_new_window'))
const dialogs = () => [...document.querySelectorAll('[role="dialog"]')].map((d) => d.getAttribute('aria-label'))

/** Runs a blocked attempt and expects the pulse and nothing else. */
async function expectBlocked(attempt: () => unknown) {
  const h = window.__hew_test!
  const read = () => ({ state: h.getStateHash(), undo: h.getUndoDepth(), selection: h.getSelection(), dialogs: dialogs() })
  const before = read()
  const pulses = getBusyPulse()
  probe.shell.length = 0
  act(() => void attempt())
  await settle(100)
  expect({
    pulsed: getBusyPulse() > pulses,
    refused: probe.refused,
    shell: probe.shell,
    after: read(),
  }).toEqual({ pulsed: true, refused: [], shell: [], after: before })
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
  // The file an open reads: one box.
  const source = new Scene()
  const sketch = source.begin_ground_sketch()
  const ring = [[0, 0], [2, 0], [2, 2], [0, 2], [0, 0]]
  for (let i = 0; i < 4; i++) {
    source.sketch_add_segment(sketch, ring[i][0], ring[i][1], 0, ring[i + 1][0], ring[i + 1][1], 0)
  }
  source.extrude_region(sketch, source.sketch_regions(sketch)[0], 1)
  probe.fileBytes = source.save()
  const material = source.add_material('Oak', 150, 100, 60, 255)
  probe.itemBytes = source.extract_material_item(material, JSON.stringify({ id: ITEM_ID, name: 'Oak', category: 'material' }))
})

beforeEach(() => {
  localStorage.clear()
  setShowWelcome(false)
  probe.refused.length = 0
  probe.shell.length = 0
  probe.listeners.clear()
  probe.drop = null
  probe.close = null
  probe.destroyed = 0
  probe.menu = null
  probe.welcome = null
  probe.pendingOpen = Promise.resolve(null)
  probe.gates.clear()
  probe.picked = null
})

afterEach(() => {
  act(() => getBusy()?.cancel())
})


/** Holds `cmd` until the returned function is called. */
function gateOn(cmd: string): () => void {
  let open = () => {}
  probe.gates.set(cmd, new Promise<void>((r) => (open = r)))
  return open
}

/** Runs `start` with `cmd` held, begins a hold meanwhile, then lets `cmd` go. */
async function holdDuring(cmd: string, start: () => void) {
  const h = await app()
  const before = h.getStateHash()
  const pulses = getBusyPulse()
  const go = gateOn(cmd)
  start()
  await settle(100)
  const token = await hold()
  probe.gates.delete(cmd)
  go()
  await settle(200)
  expect({ pulsed: getBusyPulse() > pulses, refused: probe.refused, state: h.getStateHash() }).toEqual({
    pulsed: true,
    refused: [],
    state: before,
  })
  await release(token)
}

describe('a hold that begins while an open waits on the shell (FA-1, FA-2)', () => {
  it('FA-1: openPathInPlace re-checks after the file read', async () => {
    await holdDuring('read_file', () => outsideOpen('/x/a.hew'))
  })

  it('FA-2: openDocument re-checks after the focus check', async () => {
    probe.picked = '/x/a.hew'
    await holdDuring('focus_window_with_path', () => act(() => void probe.menu.onOpen()))
  })
})
