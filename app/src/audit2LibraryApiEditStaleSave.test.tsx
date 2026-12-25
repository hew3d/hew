/** Saving a Library item edit over another writer's newer copy (desktop). */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, render, waitFor } from '@testing-library/react'
import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { setShowWelcome } from './settings/welcomeScreen'

const ITEM = 'Models/chair.hew'
const OPENED = '/lib-a/Models/chair.hew'

/** The desktop shell, in memory: the Library folder and ordinary files. */
const probe = vi.hoisted(() => {
  const state = {
    windowEvents: new Map<string, (e: { payload: string }) => void>(),
    events: new Map<string, (e: { payload: unknown }) => void>(),
    library: new Map<string, Uint8Array>(),
    libraryWrites: 0,
    documentWrites: [] as string[],
    /** False once another Library folder has been chosen. */
    openedIsInLibrary: true,
    asked: 0,
    activeTool: '',
  }
  const buffer = (b: Uint8Array): ArrayBuffer => new Uint8Array(b).buffer
  const invoke = async (cmd: string, args?: any, options?: any): Promise<unknown> => {
    switch (cmd) {
      case 'get_recents':
      case 'list_windows':
      case 'plugin_list':
        return []
      case 'take_pending_open':
      case 'take_pending_recovery':
      case 'take_pending_window_open':
      case 'updater_available':
        return null
      case 'library_get_dir':
        return state.openedIsInLibrary ? '/lib-a' : '/lib-b'
      case 'library_list':
        return [...state.library].map(([name, b]) => ({ name, size: b.length, mtime_ms: 0 }))
      case 'library_read':
        return buffer(state.library.get(args.name)!)
      case 'library_write':
        state.libraryWrites += 1
        state.library.set(decodeURIComponent(options.headers.name), new Uint8Array(args))
        return undefined
      case 'library_item_path':
        return OPENED
      case 'library_name_for_path':
        return state.openedIsInLibrary && args.path === OPENED ? ITEM : null
      case 'read_file':
        return buffer(state.library.get(ITEM)!)
      case 'write_file':
        state.documentWrites.push(String(args?.path ?? options?.headers?.path ?? ''))
        return undefined
      default:
        return undefined
    }
  }
  Object.defineProperty(window, '__TAURI_INTERNALS__', {
    value: { invoke, transformCallback: () => 0 },
    configurable: true,
  })
  return Object.assign(state, { invoke })
})

vi.mock('@tauri-apps/api/core', () => ({ invoke: probe.invoke }))
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (name: string, handler: (e: { payload: unknown }) => void) => {
    probe.events.set(name, handler)
    return () => {}
  },
  emit: async () => {},
}))
vi.mock('@tauri-apps/api/webviewWindow', () => ({
  getCurrentWebviewWindow: () => ({
    label: 'main',
    listen: async (name: string, handler: (e: { payload: string }) => void) => {
      probe.windowEvents.set(name, handler)
      return () => {}
    },
  }),
}))
vi.mock('@tauri-apps/api/webview', () => ({
  getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}))
vi.mock('@tauri-apps/api/window', () => ({
  getCurrentWindow: () => ({
    label: 'main',
    setTitle: async () => {},
    close: async () => {},
    destroy: async () => {},
    onFocusChanged: async () => () => {},
    onCloseRequested: async () => () => {},
  }),
  getAllWindows: async () => [],
}))
vi.mock('@tauri-apps/plugin-dialog', () => ({
  ask: async () => {
    probe.asked += 1
    return false
  },
}))
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: async () => {} }))
vi.mock('@tauri-apps/plugin-clipboard-manager', () => ({ readText: async () => '', writeText: async () => {} }))
vi.mock('./wasm/loader', () => ({
  loadKernel: async () => ({ version, demo_mesh: vi.fn(), newScene: () => new Scene() }),
}))
vi.mock('./viewport/Viewport', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./viewport/Viewport')>()),
  default: (p: { activeTool: string }) => {
    probe.activeTool = p.activeTool
    return null
  },
}))

import App from './App'

const settle = (ms = 300) => act(() => new Promise<void>((r) => setTimeout(r, ms)))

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
})

function itemBytes(savedAt: string): Uint8Array {
  const meta = { id: '11111111-1111-4111-8111-111111111111', name: 'Chair', savedAt }
  return new Uint8Array(new Scene().extract_document_item(JSON.stringify(meta)))
}

/** A window with the Library item open for editing. */
async function editingWindow(): Promise<void> {
  probe.library.set(ITEM, itemBytes('2026-01-01T00:00:00.000Z'))
  const view = render(<App />)
  await waitFor(() => {
    expect(probe.windowEvents.has('library-action')).toBe(true)
    expect(probe.windowEvents.has('menu-action')).toBe(true)
    expect(probe.activeTool).not.toBe('')
  }, { timeout: 15_000 })
  await settle()
  act(() => probe.windowEvents.get('library-action')!({ payload: JSON.stringify({ action: 'edit', fileName: ITEM }) }))
  await waitFor(() => expect(view.container.ownerDocument.body.textContent).toContain('from the Library'))
  await settle()
}

const save = async (): Promise<void> => {
  act(() => probe.windowEvents.get('menu-action')!({ payload: 'save' }))
  await settle(600)
}

describe('saving a Library item that another writer changed meanwhile', () => {
  // Finding A-12:
  // Held: finding A-12.
  it.fails('does not silently replace the newer item', async () => {
    await editingWindow()
    const newer = itemBytes('2026-06-01T00:00:00.000Z')
    probe.library.set(ITEM, newer)
    await save()
    // Either the newer bytes survive, or the person was asked first.
    const dialog = document.querySelector('[role="dialog"], [role="alertdialog"]')
    const askedFirst = probe.asked > 0 || dialog !== null
    expect(askedFirst || probe.library.get(ITEM)!.join() === newer.join()).toBe(true)
  })
})
