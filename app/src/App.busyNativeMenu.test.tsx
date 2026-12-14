/**
 * The macOS native menu while a plugin holds the document (docs lost-actions
 * D22, D28, D29): the `enabled` map App sends to `sync_menu_state` is each
 * item's own condition and-ed with "not blocked now", and is sent again when
 * busy changes; Open Recent greys as a whole; a blocked command's Cmd chord
 * pulses. App is mounted as the macOS desktop shell over the real kernel,
 * with the Tauri APIs stubbed.
 */
import { readFileSync } from 'node:fs'
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, waitFor } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { getBusy, getBusyPulse } from './api/busyState'
import { busyBlocks } from './busy/commandClass'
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

const settle = (ms = 60) => act(() => new Promise<void>((r) => setTimeout(r, ms)))

/** The shell's dispatch arms (native item id -> command), read from main.rs. */
const mainRs = readFileSync(
  resolve(dirname(fileURLToPath(import.meta.url)), '../../shells/tauri/src-tauri/src/main.rs'),
  'utf8',
)
const armsStart = mainRs.indexOf('fn menu_action_for(')
const ARMS = [
  ...mainRs.slice(armsStart, mainRs.indexOf('_ => return None', armsStart)).matchAll(/"([^"]+)"\s*=>\s*"([^"]+)"/g),
].map((m) => [m[1], m[2]] as const)

/** The macOS clipboard items, which the shell never registers (D29), and
 * Select All, which is never greyed (D18). */
const NEVER_GREYED = new Set([
  'edit-cut',
  'edit-copy',
  'edit-paste',
  'edit-paste-in-place',
  'edit-select-all',
])
const BLOCKED = ARMS.filter(([id, command]) => !NEVER_GREYED.has(id) && busyBlocks(command, true)).map(([id]) => id)
const LIVE = ARMS.filter(([, command]) => !busyBlocks(command, true)).map(([id]) => id)
const RECENT = 'submenu:open-recent'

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

describe('the native menu enabled map while busy (D29)', () => {
  it('greys every blocked item when busy begins, and leaves the live ones alone', async () => {
    await withSelectedBox()
    const before = menuEnabled([...BLOCKED, ...LIVE])
    // Not vacuous: the free menu has both open and closed gates.
    expect(BLOCKED.filter((id) => before[id]).length).toBeGreaterThan(20)
    expect(BLOCKED.filter((id) => !before[id]).length).toBeGreaterThan(0)
    expect(before).toMatchObject({ 'edit-undo': true, 'edit-delete': true, 'edit-ungroup': false })

    const pushes = probe.pushes.length
    await hold()
    expect(probe.pushes.length).toBeGreaterThan(pushes)
    const during = menuEnabled([...BLOCKED, ...LIVE])
    expect(BLOCKED.filter((id) => during[id])).toEqual([])
    expect(LIVE.filter((id) => during[id] !== before[id])).toEqual([])
  })

  it('keeps Select All enabled and greys Select None while busy (D18)', async () => {
    await withSelectedBox()
    await hold()
    expect(probe.pushes.some((push) => push.enabled['edit-select-all'] === false)).toBe(false)
    expect(menuEnabled(['edit-select-all', 'edit-select-none'])).toEqual({
      'edit-select-all': true,
      'edit-select-none': false,
    })
  })

  it('restores each item to its own condition when the run ends', async () => {
    await withSelectedBox()
    const ids = [...BLOCKED, ...LIVE]
    const before = menuEnabled(ids)
    const token = await hold()
    act(() => window.__hew_test!.endCompound(token))
    await settle(150)
    expect(menuEnabled(ids)).toEqual(before)
  })

  it('restores them after Cancel too', async () => {
    await withSelectedBox()
    const ids = [...BLOCKED, ...LIVE]
    const before = menuEnabled(ids)
    await hold()
    act(() => getBusy()!.cancel())
    await settle(150)
    expect(menuEnabled(ids)).toEqual(before)
  })

  it('greys Open Recent as a whole while busy (D22)', async () => {
    await app()
    expect(menuEnabled([RECENT])[RECENT]).toBe(true)
    const token = await hold()
    expect(menuEnabled([RECENT])[RECENT]).toBe(false)
    act(() => window.__hew_test!.endCompound(token))
    await settle(150)
    expect(menuEnabled([RECENT])[RECENT]).toBe(true)
  })
})

describe('a Cmd chord of a greyed item (D28)', () => {
  it.each([
    ['Cmd+S', { key: 's', code: 'KeyS' }],
    ['Cmd+O', { key: 'o', code: 'KeyO' }],
    ['Cmd+G', { key: 'g', code: 'KeyG' }],
  ])('%s reaches the page, pulses and does nothing', async (_name, key) => {
    const h = await withSelectedBox()
    await hold()
    const state = h.getStateHash()
    const pulses = getBusyPulse()
    probe.shell.length = 0
    act(() => void fireEvent.keyDown(document.body, { ...key, metaKey: true }))
    await settle(100)
    expect({
      pulsed: getBusyPulse() > pulses,
      refused: probe.refused,
      shell: probe.shell,
      state: h.getStateHash(),
    }).toEqual({ pulsed: true, refused: [], shell: [], state })
  })
})
