/**
 * The desktop shell's routes while a plugin holds the document (docs
 * lost-actions D21 to D23, D30): files opened from outside the window wait
 * and open afterwards, in order; opens made inside the window pulse and do
 * nothing; the Library window's actions, the native menu and file drops are
 * floored; closing the window is unchanged. App is mounted over the real
 * compiled kernel and the real Viewport, with the Tauri APIs stubbed.
 * Shell calls with an effect (dialogs, reads, writes, new windows) are
 * recorded, and every `DocumentBusy` the kernel raises.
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
  }
  const EFFECTS =
    /^(pick_|write_|read_file$|open_|new_window$|focus_window|push_recent$|set_document_path$|library_write$|library_delete$|print_|clipboard_set$)/
  const invoke = async (cmd: string, args?: any): Promise<unknown> => {
    if (EFFECTS.test(cmd)) state.shell.push(args?.path === undefined ? cmd : `${cmd} ${args.path}`)
    switch (cmd) {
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
})

afterEach(() => {
  act(() => getBusy()?.cancel())
})

// ---------------------------------------------------------------- outside opens (D22)

describe('a file opened from outside the window while busy (D22)', () => {
  it('opens at once when the document is free', async () => {
    const h = await app()
    act(() => void h.drawBox([0, 0, 0], [1, 1, 0], 1))
    await settle()
    probe.shell.length = 0
    outsideOpen('/models/a.hew')
    await settle()
    expect(opens()).toEqual(['open_in_new_window /models/a.hew'])
  })

  it('waits for the run to end, then opens each in order (OS open file, second launch)', async () => {
    const { token } = await heldDirtyApp()
    outsideOpen('/models/a.hew')
    outsideOpen('/models/b.hew')
    outsideOpen('/models/c.hew')
    await settle()
    expect(probe.shell).toEqual([])
    expect(probe.refused).toEqual([])
    await release(token)
    expect(opens()).toEqual([
      'open_in_new_window /models/a.hew',
      'open_in_new_window /models/b.hew',
      'open_in_new_window /models/c.hew',
    ])
    expect(probe.refused).toEqual([])
  })

  it('still opens after Cancel ends the run', async () => {
    await heldDirtyApp()
    outsideOpen('/models/a.hew')
    await settle()
    expect(probe.shell).toEqual([])
    await cancel()
    expect(opens()).toEqual(['open_in_new_window /models/a.hew'])
    expect(probe.refused).toEqual([])
  })

  it('does not open it a second time after the next run', async () => {
    const { token } = await heldDirtyApp()
    outsideOpen('/models/a.hew')
    await release(token)
    expect(opens()).toHaveLength(1)
    const again = await hold()
    await release(again)
    expect(opens()).toEqual([])
  })

  it('loads into a pristine window after the run, not during it', async () => {
    const h = await app()
    const token = await hold()
    outsideOpen('/models/a.hew')
    await settle()
    expect(probe.shell).toEqual([])
    expect(probe.refused).toEqual([])
    await release(token)
    expect(probe.shell).toContain('read_file /models/a.hew')
    expect(h.getObjectCount()).toBe(1)
    expect(probe.refused).toEqual([])
  })

  it('keeps the cold-start path (take_pending_open) that arrives during a run', async () => {
    let hand!: (path: string) => void
    probe.pendingOpen = new Promise<string>((r) => (hand = r))
    const h = await app()
    const token = await hold()
    await act(async () => hand('/models/cold.hew'))
    await settle()
    expect(probe.shell).toEqual([])
    expect(probe.refused).toEqual([])
    await release(token)
    expect(probe.shell).toContain('read_file /models/cold.hew')
    expect(h.getObjectCount()).toBe(1)
  })
})

// ---------------------------------------------------------------- opens made in the window (D22)

describe('an open made inside the window while busy (D22)', () => {
  it.each([
    ['File ▸ Open', () => probe.menu.onOpen()],
    ['Open Recent', () => probe.menu.onOpenRecent('/models/a.hew')],
  ])('%s pulses, opens nothing, and is not kept for later', async (_name, choose) => {
    const { token } = await heldDirtyApp()
    await expectBlocked(choose)
    probe.shell.length = 0
    await release(token)
    expect(probe.shell.filter((c) => /^(open_|read_file|pick_)/.test(c))).toEqual([])
  })

  it.each([
    ['Open', () => probe.welcome.onOpen()],
    ['a recent file', () => probe.welcome.onOpenRecent('/models/a.hew')],
  ])('the welcome list: %s pulses and opens nothing', async (_name, choose) => {
    setShowWelcome(true)
    await app()
    await waitFor(() => expect(probe.welcome).not.toBeNull())
    const token = await hold()
    const pulses = getBusyPulse()
    act(() => void choose())
    await settle()
    expect({ pulsed: getBusyPulse() > pulses, shell: probe.shell, refused: probe.refused }).toEqual({
      pulsed: true,
      shell: [],
      refused: [],
    })
    await release(token)
    expect(probe.shell.filter((c) => /^(open_|read_file|pick_)/.test(c))).toEqual([])
  })
})

// ---------------------------------------------------------------- the Library window and the native menu

describe('the Library window’s actions while busy (D18, D21)', () => {
  it.each(['insert', 'open', 'edit', 'paint', 'add-palette', 'use-profile'])('%s pulses and does nothing', async (action) => {
    await heldDirtyApp()
    await waitFor(() => expect(probe.listeners.has('library-action')).toBe(true))
    const h = window.__hew_test!
    const before = h.getStateHash()
    const pulses = getBusyPulse()
    const send = probe.listeners.get('library-action')!
    act(() => void send({ payload: JSON.stringify({ action, fileName: 'Materials/Oak.hew' }) }))
    await settle(200)
    expect({
      pulsed: getBusyPulse() > pulses,
      refused: probe.refused,
      // Reading the item is harmless; writing or opening it is not.
      shell: probe.shell.filter((c) => c !== 'library_read'),
      state: h.getStateHash(),
      dialogs: dialogs(),
    }).toEqual({ pulsed: true, refused: [], shell: [], state: before, dialogs: [] })
  })
})

describe('the native menu while busy (D21)', () => {
  const nativeMenu = (id: string) => probe.listeners.get('menu-action')!({ payload: id })

  it.each(['new', 'open', 'save', 'save-as', 'import', 'export', 'edit-delete', 'tool-line'])(
    '%s pulses and does nothing',
    async (id) => {
      await heldDirtyApp()
      await expectBlocked(() => nativeMenu(id))
    },
  )

  it('Settings opens as it does when free', async () => {
    await app()
    const page = () => document.querySelector('[data-settings-page]')
    act(() => void nativeMenu('open-settings'))
    await settle()
    expect(page()).not.toBeNull()
    act(() => void nativeMenu('open-settings'))
    await settle()
    await hold()
    const pulses = getBusyPulse()
    probe.shell.length = 0
    act(() => void nativeMenu('open-settings'))
    await settle()
    expect({ pulsed: getBusyPulse() > pulses, open: page() !== null }).toEqual({ pulsed: false, open: true })
    expect(probe.shell).not.toContain('open_settings_window')
  })
})

// ---------------------------------------------------------------- drops (D30)

describe('a file dragged over the desktop window while busy (D30)', () => {
  const surface = () => document.querySelector('[data-testid="vp-host"]')!.parentElement as HTMLElement
  const drag = (payload: Record<string, unknown>) => act(() => void probe.drop!({ payload }))
  const position = { x: 10, y: 10 }

  it('shows no cue for a file it can open when free', async () => {
    await app()
    drag({ type: 'enter', paths: ['/x/a.hew'], position })
    expect(surface().getAttribute('data-drop-cue')).toBeNull()
  })

  it.each(['/x/a.hew', '/x/house.skp', '/x/part.stl', '/x/photo.png'])(
    '%s: not-allowed cue and cursor from enter until leave',
    async (path) => {
      await heldDirtyApp()
      drag({ type: 'enter', paths: [path], position })
      expect(surface().getAttribute('data-drop-cue')).toBe('not-allowed')
      expect(surface().style.cursor).toBe('not-allowed')
      drag({ type: 'over', position })
      expect(surface().getAttribute('data-drop-cue')).toBe('not-allowed')
      drag({ type: 'leave' })
      expect(surface().getAttribute('data-drop-cue')).toBeNull()
    },
  )

  it.each(['/x/a.hew', '/x/house.skp', '/x/part.stl', '/x/photo.png'])(
    '%s: the drop pulses, does nothing, and is not kept for later',
    async (path) => {
      const { token } = await heldDirtyApp()
      drag({ type: 'enter', paths: [path], position })
      await expectBlocked(() => probe.drop!({ payload: { type: 'drop', paths: [path], position } }))
      expect(surface().getAttribute('data-drop-cue')).toBeNull()
      probe.shell.length = 0
      await release(token)
      expect(probe.shell.filter((c) => /^(open_|read_file)/.test(c))).toEqual([])
    },
  )
})

// ---------------------------------------------------------------- closing the window (D23)

describe('closing the window while busy is unchanged (D23)', () => {
  const requestClose = async () => {
    const preventDefault = vi.fn()
    await act(async () => void probe.close!({ preventDefault }))
    await settle(100)
  }

  it('closes a clean document at once', async () => {
    await app()
    await hold()
    await requestClose()
    expect(probe.destroyed).toBe(1)
    expect(probe.refused).toEqual([])
  })

  it('asks about unsaved changes, and Don’t Save closes', async () => {
    await heldDirtyApp()
    await requestClose()
    expect(probe.destroyed).toBe(0)
    fireEvent.click(await screen.findByRole('button', { name: /Don.t Save/ }))
    await settle(100)
    expect(probe.destroyed).toBe(1)
    expect(probe.refused).toEqual([])
  })

  it('does not save or close from the prompt’s Save', async () => {
    await heldDirtyApp()
    await requestClose()
    probe.shell.length = 0
    fireEvent.click(await screen.findByRole('button', { name: 'Save' }))
    await settle(100)
    expect({ destroyed: probe.destroyed, shell: probe.shell, refused: probe.refused }).toEqual({
      destroyed: 0,
      shell: [],
      refused: [],
    })
  })
})
