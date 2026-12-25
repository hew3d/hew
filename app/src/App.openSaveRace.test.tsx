/**
 * A Save asked for while an in-place open is still on its way to the screen
 * writes the document that is loaded to its own file, or asks where: never
 * over the file of the document it replaced. The Save is queued from inside
 * the load, so it runs once the load's synchronous work has ended and before
 * anything React left for a later task, as input that arrived meanwhile does.
 * Same harness as round3.openRoutes.test.tsx, real kernel.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { getBusy } from './api/busyState'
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
    /** Reads of a path that wait for a test to release them. */
    pathGates: new Map<string, Promise<void>>(),
    picked: null as string | null,
    /** An older shell: no window can be made for an open. */
    noNewWindow: false,
    /** The shell's recents list, most recent first. */
    recents: [] as string[],
    /** Runs once, queued from inside the next load. */
    onLoad: null as null | (() => void),
    runOp: null as null | ((op: string, args: Record<string, unknown>) => Promise<unknown>),
    skpBytes: new Uint8Array() as Uint8Array,
    stlBytes: new Uint8Array() as Uint8Array,
    /** The bytes `read_file` serves for a path, else `fileBytes`. */
    files: new Map<string, Uint8Array>(),
  }
  const EFFECTS =
    /^(pick_|write_|read_file$|open_|new_window$|focus_window|push_recent$|set_document_path$|library_write$|library_delete$|print_|clipboard_set$)/
  const invoke = async (cmd: string, args?: any, opts?: { headers?: { path?: string } }): Promise<unknown> => {
    const gate = state.gates.get(cmd)
    const sent = args?.path ?? (opts?.headers?.path === undefined ? undefined : decodeURIComponent(opts.headers.path))
    if (EFFECTS.test(cmd)) state.shell.push(sent === undefined ? cmd : `${cmd} ${sent}`)
    if (gate !== undefined) await gate
    const pathGate = cmd === 'read_file' ? state.pathGates.get(args?.path) : undefined
    if (pathGate !== undefined) await pathGate
    switch (cmd) {
      case 'pick_open_path':
        return state.picked
      case 'get_recents':
        return [...state.recents]
      case 'push_recent':
        state.recents = [args.path, ...state.recents.filter((p) => p !== args.path)]
        return undefined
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
      case 'open_in_new_window':
        if (state.noNewWindow) throw new Error('no such command')
        return undefined
      case 'read_file':
        return (state.files.get(args?.path) ?? state.fileBytes).slice().buffer
      default:
        return undefined
    }
  }
  // Both the mocked module and the real one (which forwards here) answer.
  Object.defineProperty(window, '__TAURI_INTERNALS__', {
    value: { invoke: (cmd: string, args?: any, opts?: any) => invoke(cmd, args, opts), transformCallback: () => 0 },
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
            // Every load reads the saved camera while it shows the document.
            const queued = key === 'camera_state' ? probe.onLoad : null
            if (queued !== null) {
              probe.onLoad = null
              queueMicrotask(queued)
            }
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

vi.mock('./api/liveBridge', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./api/liveBridge')>()
  return {
    ...actual,
    installLiveBridge: (deps: { runOp?: typeof probe.runOp }) => {
      probe.runOp = deps.runOp ?? null
      return () => {}
    },
  }
})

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

const outsideOpen = (path: string) => act(() => void probe.listeners.get('menu-open-path')!({ payload: path }))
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
  probe.skpBytes = (source.save_skp('skp2017', 'm', false) as { bytes: Uint8Array }).bytes
  // One triangle.
  probe.stlBytes = new TextEncoder().encode(
    'solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1000 0 0\nvertex 0 1000 0\nendloop\nendfacet\nendsolid t\n',
  )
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
  probe.pathGates.clear()
  probe.picked = null
  probe.noNewWindow = false
  probe.files.clear()
  probe.onLoad = null
  probe.recents = []
})

afterEach(() => {
  act(() => getBusy()?.cancel())
})



/** The document writes the shell was asked for, as `command path`. */
const writes = (): string[] => probe.shell.filter((c) => /^write_/.test(c))

const askForSave = {
  'the keyboard': () => {
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 's', code: 'KeyS', ctrlKey: true, bubbles: true, cancelable: true }))
  },
  'the menu bar': () => void probe.menu.onSave(),
  'the native menu': () => probe.listeners.get('menu-action')!({ payload: 'save' }),
  'the live API': () => void probe.runOp!('save', {}),
}

/** Waits for the load that `probe.onLoad` was set up for. How long an open
 *  takes depends on the machine, so no fixed wait will do. */
const landed = () => waitFor(() => expect(probe.onLoad, 'the load ran').toBeNull(), { timeout: 15_000 })

/** The window holds /x/a.hew; a second open then replaces it in place (an
 *  older shell cannot make a window for it). */
async function holdingA() {
  await app()
  probe.onLoad = () => {}
  outsideOpen('/x/a.hew')
  await landed()
  await settle(200)
  probe.noNewWindow = true
}

describe('a Save asked for while an open lands never writes the earlier file', () => {
  describe.each([
    ['a .hew opened by path', '/x/b.hew', () => outsideOpen('/x/b.hew')],
    [
      'a .hew picked through Open',
      '/x/b.hew',
      () => {
        probe.picked = '/x/b.hew'
        act(() => void probe.listeners.get('menu-action')!({ payload: 'open' }))
      },
    ],
    [
      'a .skp opened by path',
      '/x/b.skp',
      () => {
        probe.files.set('/x/b.skp', probe.skpBytes)
        outsideOpen('/x/b.skp')
      },
    ],
  ])('%s', (_route, path, open) => {
    it.each(Object.entries(askForSave))('from %s', async (_name, ask) => {
      await holdingA()
      probe.onLoad = ask
      open()
      await landed()
      await waitFor(() => expect(writes()).not.toEqual([]), { timeout: 15_000 })
      // Long enough for a second, wrong write to show.
      await settle(600)
      expect(writes()).toEqual([`write_file_bytes ${path}`])
    })
  })

  it.each(Object.entries(askForSave))('an import, from %s', async (_name, ask) => {
    await holdingA()
    probe.files.set('/x/b.stl', probe.stlBytes)
    probe.onLoad = ask
    outsideOpen('/x/b.stl')
    const units = await screen.findByRole('dialog', { name: /stl/i })
    fireEvent.click(within(units).getByRole('button', { name: /import|ok|continue/i }))
    await landed()
    await settle(600)
    expect(writes()).toEqual([])
  })
})

// The in-app Open Recent menu (desktop Linux) reads the shell's list, which
// has to be read after the open has added the file to it.
describe('Open Recent lists the file just opened', () => {
  it.each([
    ['a .hew', '/x/b.hew'],
    ['a .skp', '/x/b.skp'],
  ])('%s picked through Open', async (_kind, path) => {
    await holdingA()
    if (path.endsWith('.skp')) probe.files.set(path, probe.skpBytes)
    probe.picked = path
    act(() => void probe.listeners.get('menu-action')!({ payload: 'open' }))
    await waitFor(() => expect(probe.menu.recentFiles).toEqual([path, '/x/a.hew']), { timeout: 15_000 })
  })
})
