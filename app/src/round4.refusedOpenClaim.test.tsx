/**
 * An open that replaces the document in place and is refused leaves the
 * window's claim on its file where it was: the shell keeps pointing a second
 * open of that file at this window. Same harness as round3.openRoutes.test.tsx,
 * real kernel.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react'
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
    /** The bytes `read_file` serves for a path, else `fileBytes`. */
    files: new Map<string, Uint8Array>(),
  }
  const EFFECTS =
    /^(pick_|write_|read_file$|open_|new_window$|focus_window|push_recent$|set_document_path$|library_write$|library_delete$|print_|clipboard_set$)/
  const invoke = async (cmd: string, args?: any): Promise<unknown> => {
    const gate = state.gates.get(cmd)
    if (EFFECTS.test(cmd)) state.shell.push(args?.path === undefined ? cmd : `${cmd} ${args.path}`)
    if (gate !== undefined) await gate
    const pathGate = cmd === 'read_file' ? state.pathGates.get(args?.path) : undefined
    if (pathGate !== undefined) await pathGate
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
})

afterEach(() => {
  act(() => getBusy()?.cancel())
})



/** The last path the window told the shell it holds, or null for none. */
const lastClaim = (): string | null => {
  const claims = probe.shell.filter((c) => c === 'set_document_path' || c.startsWith('set_document_path '))
  const last = claims[claims.length - 1]
  return last === undefined || last === 'set_document_path' ? null : last.slice('set_document_path '.length)
}

describe('a refused in-place open keeps the window path claim', () => {
  it('a .skp the reader refuses leaves the claim on the earlier file', async () => {
    const h = await app()
    // The window opens /x/a.hew, which binds it to that file.
    outsideOpenAndWait('/x/a.hew')
    await settle(200)
    expect(h.getObjectCount()).toBe(1)
    expect(lastClaim()).toBe('/x/a.hew')

    // An older shell cannot make a window for the next open, so it replaces
    // the document in place; the reader refuses the file.
    probe.noNewWindow = true
    probe.files.set('/x/bad.skp', new Uint8Array([1, 2, 3, 4]))
    const before = h.getStateHash()
    outsideOpenAndWait('/x/bad.skp')
    await settle(400)

    expect(h.getStateHash(), 'the earlier document is untouched').toBe(before)
    expect(h.getObjectCount()).toBe(1)
    // The claim taken for the open was given back, to the earlier file, not
    // dropped.
    expect(lastClaim()).toBe('/x/a.hew')
    expect(probe.refused).toEqual([])
  })

  it('a .hew the kernel refuses leaves the claim on the earlier file', async () => {
    const h = await app()
    outsideOpenAndWait('/x/a.hew')
    await settle(200)
    expect(lastClaim()).toBe('/x/a.hew')

    probe.noNewWindow = true
    probe.files.set('/x/bad.hew', new Uint8Array([9, 9, 9, 9]))
    const before = h.getStateHash()
    outsideOpenAndWait('/x/bad.hew')
    await settle(400)

    expect(h.getStateHash()).toBe(before)
    expect(lastClaim()).toBe('/x/a.hew')
  })
})

describe('a second open refused by the hold leaves the first open\'s claim alone', () => {
  it('the claim stays on the file the running open took, not the earlier document', async () => {
    const h = await app()
    outsideOpenAndWait('/x/a.hew')
    await settle(200)
    expect(h.getObjectCount()).toBe(1)
    expect(lastClaim()).toBe('/x/a.hew')

    probe.noNewWindow = true
    probe.files.set('/x/first.skp', new Uint8Array([1, 2, 3, 4]))
    probe.files.set('/x/second.skp', new Uint8Array([5, 6, 7, 8]))
    // Both opens get past the guards and claim their path before either
    // read ends; the first then takes the hold and stops at its overlay's
    // paint (frames wait) while the second finds the document held.
    let release!: () => void
    probe.gates.set('read_file', new Promise<void>((r) => (release = r)))
    const frames: FrameRequestCallback[] = []
    const raf = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => frames.push(cb))
    try {
      outsideOpenAndWait('/x/first.skp')
      await settle(100)
      outsideOpenAndWait('/x/second.skp')
      await settle(200)
      expect(lastClaim()).toBe('/x/second.skp')
      release()
      await settle(300)
      // The second open was refused by the hold: its claim is gone, and the
      // path the first open claimed is the one the shell holds again.
      expect(lastClaim()).toBe('/x/first.skp')
    } finally {
      release()
      raf.mockRestore()
      frames.forEach((cb) => cb(performance.now()))
      await settle(400)
    }
  })
})

describe('opens whose claims overlap give them back in either order', () => {
  it('the first of two overlapping opens failing first still leaves the claim on the earlier file', async () => {
    const h = await app()
    outsideOpenAndWait('/x/a.hew')
    await settle(200)
    expect(h.getObjectCount()).toBe(1)

    probe.noNewWindow = true
    probe.files.set('/x/first.skp', new Uint8Array([1, 2, 3, 4]))
    probe.files.set('/x/second.skp', new Uint8Array([5, 6, 7, 8]))
    // The second open claims its path and waits to read; the first, which
    // claimed before it, is refused by the reader and gives up while the
    // second's claim is the shell's current one.
    let release!: () => void
    let releaseFirst!: () => void
    probe.pathGates.set('/x/first.skp', new Promise<void>((r) => (releaseFirst = r)))
    probe.pathGates.set('/x/second.skp', new Promise<void>((r) => (release = r)))
    outsideOpenAndWait('/x/first.skp')
    await settle(30)
    outsideOpenAndWait('/x/second.skp')
    await settle(100)
    releaseFirst()
    await settle(300)
    expect(lastClaim()).toBe('/x/second.skp')
    release()
    await settle(400)
    // The second is refused too: the claim is back on the document the window
    // still shows, not on the first open's file.
    expect(h.getObjectCount()).toBe(1)
    expect(lastClaim()).toBe('/x/a.hew')
  })
})

function outsideOpenAndWait(path: string) {
  act(() => void probe.listeners.get('menu-open-path')!({ payload: path }))
}
