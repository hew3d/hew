/**
 * The document window's half of the desktop Library window while a plugin
 * command holds the document (lost-actions D18, D21): every change of busy
 * is pushed over the placements bridge as `busyReason` (the reason sentence,
 * or `null`), a Library window that opens or a focus during a run gets it
 * too, and a built-in profile picked there during a run is floored. The
 * Library window's half is `panels/LibraryWindow.busy.test.tsx`; the file
 * actions' floor is `App.busyFloorTauri.test.tsx`.
 *
 * App is mounted over the real compiled kernel with the Tauri APIs stubbed
 * and the Viewport replaced by a prop recorder.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, render, waitFor } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { getBusyPulse, setBusy } from './api/busyState'
import { setShowWelcome } from './settings/welcomeScreen'
import { hold, REASON, release } from './test/busyKit'
import { requiresPreview } from './test/requiresPreview'

const probe = vi.hoisted(() => {
  const state = {
    /** Parsed payloads of every placements push. */
    pushes: [] as { busyReason?: string | null }[],
    events: new Map<string, (e: { payload: unknown }) => void>(),
    windowEvents: new Map<string, (e: { payload: string }) => void>(),
    activeTool: '',
  }
  const invoke = async (cmd: string, args?: { payload?: string }): Promise<unknown> => {
    if (cmd === 'library_push_placements') state.pushes.push(JSON.parse(args!.payload!))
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
vi.mock('@tauri-apps/plugin-dialog', () => ({ ask: async () => true }))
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

const settle = (ms = 80) => act(() => new Promise<void>((r) => setTimeout(r, ms)))
const lastReason = () => probe.pushes.at(-1)?.busyReason

/** A fresh App, the Library bridge registered and its first push seen. */
async function app(): Promise<void> {
  render(<App />)
  await waitFor(() => {
    expect(probe.events.has('library-placements-request')).toBe(true)
    expect(probe.windowEvents.has('library-action')).toBe(true)
    expect(probe.windowEvents.has('tauri://focus')).toBe(true)
    expect(probe.activeTool).not.toBe('')
    expect(probe.pushes.length).toBeGreaterThan(0)
  }, { timeout: 15_000 })
  await settle()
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
  probe.pushes.length = 0
  probe.events.clear()
  probe.windowEvents.clear()
  probe.activeTool = ''
})

afterEach(() => act(() => setBusy(null)))

describe('the Library window is told when the document is held (D18)', () => {
  it('pushes the reason when a run starts and null when it ends', async () => {
    await app()
    expect(lastReason() ?? null).toBeNull()
    hold()
    await waitFor(() => expect(lastReason()).toBe(REASON))
    release()
    await waitFor(() => expect(lastReason()).toBeNull())
  })

  it('pushes the new reason when one run follows another', async () => {
    await app()
    hold()
    await waitFor(() => expect(lastReason()).toBe(REASON))
    act(() =>
      setBusy({ plugin: 'com.example.parts', pluginName: 'Parts Lists', label: null, startedAt: 1, cancel: () => {} }),
    )
    await waitFor(() => expect(lastReason()).toBe('Waiting for Parts Lists to finish'))
  })

  it('a Library window that opens during a run is sent the reason', async () => {
    await app()
    hold()
    await settle()
    probe.pushes.length = 0
    act(() => probe.events.get('library-placements-request')!({ payload: {} }))
    await waitFor(() => expect(lastReason()).toBe(REASON))
  })

  it('focusing this window during a run sends the reason', async () => {
    await app()
    hold()
    await settle()
    probe.pushes.length = 0
    act(() => probe.windowEvents.get('tauri://focus')!({ payload: '' }))
    await waitFor(() => expect(lastReason()).toBe(REASON))
  })
})

describe('a built-in profile picked in the Library window (D21)', () => {
  const useOgee = () =>
    probe.windowEvents.get('library-action')!({
      payload: JSON.stringify({ action: 'use-profile', fileName: 'builtin:ogee' }),
    })

  it('pulses and arms nothing while busy, and arms Fillet once free', async (ctx) => {
    requiresPreview(ctx, 'fillet')
    await app()
    const tool = probe.activeTool
    hold()
    await settle()
    const pulses = getBusyPulse()
    act(() => void useOgee())
    await settle(200)
    expect({ pulsed: getBusyPulse() > pulses, tool: probe.activeTool }).toEqual({ pulsed: true, tool })
    release()
    await settle()
    act(() => void useOgee())
    await waitFor(() => expect(probe.activeTool).toBe('Fillet'))
  })
})
