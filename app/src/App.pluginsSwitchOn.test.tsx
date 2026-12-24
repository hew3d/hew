/**
 * A window that is open when the Plugins switch is turned on (from the
 * Settings window) runs a plugin host without a restart. Until it does, the
 * shell knows of no host and `hew.plugin.dev` is refused `plugins_off`.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, render, waitFor } from '@testing-library/react'
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from './wasm/pkg/wasm_api.js'
import { setShowWelcome } from './settings/welcomeScreen'
import { requiresPreview } from './test/requiresPreview'

// The window loads with the Plugins switch off.
const startHost = vi.hoisted(() => {
  localStorage.removeItem('hew.settings.preview')
  return vi.fn(() => () => {})
})

vi.mock('./preview/loaderRoots', async (importOriginal) => ({
  ...(await importOriginal<typeof import('./preview/loaderRoots')>()),
  loadPluginHost: async () => startHost,
}))

vi.mock('./wasm/loader', () => ({
  loadKernel: async () => ({ version, demo_mesh: vi.fn(), newScene: () => new Scene() }),
}))

// jsdom has no WebGL: every renderer method does nothing.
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

beforeAll(async () => {
  const here = dirname(fileURLToPath(import.meta.url))
  const bytes = await readFile(resolve(here, './wasm/pkg/wasm_api_bg.wasm'))
  await init({ module_or_path: bytes })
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

beforeEach((ctx) => {
  requiresPreview(ctx, 'plugins')
  setShowWelcome(false)
})

afterAll(() => vi.unstubAllGlobals())

/** The switch as another window writes it. */
function switchPluginsOnElsewhere() {
  const key = 'hew.settings.preview'
  const value = JSON.stringify({ off: [], on: ['plugins'] })
  localStorage.setItem(key, value)
  window.dispatchEvent(new StorageEvent('storage', { key, newValue: value }))
}

describe('the Plugins switch turned on with a document window open', () => {
  it('starts a plugin host in that window', async () => {
    render(<App />)
    await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
    // Off: no host.
    expect(startHost).not.toHaveBeenCalled()
    await act(async () => switchPluginsOnElsewhere())
    await waitFor(() => expect(startHost).toHaveBeenCalledTimes(1), { timeout: 3_000 })
  })
})
