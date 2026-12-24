/**
 * The Plugins switch turned off and on again with a document window open
 * stops that window's plugin host and starts a new one.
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
const { startHost, stopHost } = vi.hoisted(() => {
  localStorage.removeItem('hew.settings.preview')
  const stopHost = vi.fn()
  return { stopHost, startHost: vi.fn(() => stopHost) }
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
function switchPluginsElsewhere(on: boolean) {
  const key = 'hew.settings.preview'
  const value = JSON.stringify({ off: [], on: on ? ['plugins'] : [] })
  localStorage.setItem(key, value)
  window.dispatchEvent(new StorageEvent('storage', { key, newValue: value }))
}

describe('the Plugins switch with a document window open', () => {
  it('stops the host when turned off and starts another when turned on again', async () => {
    render(<App />)
    await waitFor(() => expect(window.__hew_test?.isReady()).toBe(true), { timeout: 15_000 })
    await act(async () => switchPluginsElsewhere(true))
    await waitFor(() => expect(startHost).toHaveBeenCalledTimes(1), { timeout: 3_000 })
    expect(stopHost).not.toHaveBeenCalled()
    await act(async () => switchPluginsElsewhere(false))
    expect(stopHost).toHaveBeenCalledTimes(1)
    expect(startHost).toHaveBeenCalledTimes(1)
    await act(async () => switchPluginsElsewhere(true))
    await waitFor(() => expect(startHost).toHaveBeenCalledTimes(2), { timeout: 3_000 })
    expect(stopHost).toHaveBeenCalledTimes(1)
  })
})
