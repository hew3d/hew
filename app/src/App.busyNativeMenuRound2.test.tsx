/**
 * The macOS native menu while a plugin holds the document, round 2 (review
 * findings D7 and D18). On macOS the four clipboard items and Edit > Select
 * All keep their key equivalents: a disabled item has no key equivalent, and
 * the key must reach a focused text field. App is mounted as the macOS
 * desktop shell over the real kernel, with the Tauri APIs stubbed; the setup
 * mirrors App.busyNativeMenu.test.tsx.
 */
import { readFileSync } from 'node:fs'
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, render, waitFor } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { getBusy } from './api/busyState'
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

/** The macOS clipboard items, which the shell never greys (D29). */
const CLIPBOARD = ['edit-cut', 'edit-copy', 'edit-paste', 'edit-paste-in-place'] as const
const NEVER_GREYED = new Set<string>([...CLIPBOARD, 'edit-select-all'])
const BLOCKED = ARMS.filter(([id, command]) => !NEVER_GREYED.has(id) && busyBlocks(command, true)).map(([id]) => id)
const LIVE = ARMS.filter(([, command]) => !busyBlocks(command, true)).map(([id]) => id)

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

describe('macOS clipboard items and Select All while busy (D7, D18)', () => {
  it('never sends a greyed Select All to the shell while busy (D18)', async () => {
    await withSelectedBox()
    await hold()
    expect(probe.pushes.some((push) => push.enabled['edit-select-all'] === false)).toBe(false)
    expect(menuEnabled(['edit-select-all'])['edit-select-all']).toBe(true)
  })

  it('greys Select None while busy like any other item (lead ruling)', async () => {
    await withSelectedBox()
    await hold()
    expect(menuEnabled(['edit-select-none'])['edit-select-none']).toBe(false)
  })

  it('leaves the four clipboard items at their own condition while busy on macOS (D7)', async () => {
    await withSelectedBox()
    const before = menuEnabled([...CLIPBOARD])
    await hold()
    expect(menuEnabled([...CLIPBOARD])).toEqual(before)
  })

  it('still greys the other blocked items while Select All and the clipboard stay live (D18 not vacuous)', async () => {
    await withSelectedBox()
    await hold()
    const ids = [...BLOCKED, ...LIVE, 'edit-select-all']
    const during = menuEnabled(ids)
    expect(BLOCKED.filter((id) => during[id])).toEqual([])
    expect(during['edit-select-all']).toBe(true)
  })
})
