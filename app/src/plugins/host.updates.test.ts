// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * The update notice in Shop Mode (INDEX-PLAN I54): the Shop host toasts a
 * new `update` offer once, from the cached view, without fetching.
 */

import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import type { LiveBridgeDeps } from '../api/liveBridge'
import { indexView, listedPlugin, offer } from './indexViewKit'
import type { PluginStoreAccess } from './storeAccess'
import type { IndexView } from './types'

const fake = vi.hoisted(() => ({ view: null as unknown, refresh: null as unknown, listeners: new Set<() => void>() }))

vi.mock('./installer', async (original) => {
  const real = await original<typeof import('./installer')>()
  return {
    ...real,
    startPluginListCheck: async () => {},
    pluginInstaller: () => ({
      ...real.makeWebInstaller({ wasm: async () => ({}) as never }),
      indexStartCheck: async () => {},
      indexView: async () => fake.view,
      indexRefresh: fake.refresh,
      onChanged: (fn: () => void) => {
        fake.listeners.add(fn)
        return () => void fake.listeners.delete(fn)
      },
    }),
  }
})

vi.mock('./storeAccess', async (original) => {
  const real = await original<typeof import('./storeAccess')>()
  const store: PluginStoreAccess = {
    list: async () => [],
    readFile: async () => new ArrayBuffer(0),
    onChanged: () => () => {},
    onStorageChanged: () => () => {},
    onDevChanged: () => () => {},
  }
  return { ...real, storeAccessForWindow: () => store }
})

let startPluginHost: typeof import('./host').startPluginHost
beforeAll(async () => {
  ;({ startPluginHost } = await import('./host'))
}, 60_000)

const bridge: LiveBridgeDeps = { getScene: () => null, getViewportApi: () => null, reconcile: vi.fn() }
// Shop Mode has no Library Plugins side: plugins are managed in its Settings.
const NOTICE = 'Alpha 1.2.0 is available. Update in Settings > Plugins.'

function updating(): IndexView {
  const theOffer = offer('update', { version: '1.2.0' })
  return indexView({
    plugins: [listedPlugin('com.example.alpha', 'Alpha', { shop: true, offer: theOffer })],
    installed: [{ id: 'com.example.alpha', offer: theOffer, previousBlocked: false }],
    updates: 1,
  })
}

describe('the update notice in Shop Mode (I54)', () => {
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    localStorage.clear()
    fake.listeners.clear()
    fake.refresh = vi.fn()
  })
  afterEach(() => localStorage.clear())

  const start = (toast: (message: string) => void): (() => void) => startPluginHost({ bridge, toast, platform: 'shop', harness: null })
  const said = (toast: ReturnType<typeof vi.fn>) => toast.mock.calls.filter((c) => c[0] === NOTICE).length

  it('toasts an update the cached view already has, once across starts', async () => {
    fake.view = updating()
    const toast = vi.fn()
    const stop = start(toast)
    try {
      await vi.waitFor(() => expect(said(toast)).toBe(1))
      expect(localStorage.getItem('hew.plugin.updates')).toBe('1')
      expect(fake.refresh).not.toHaveBeenCalled()
    } finally {
      stop()
    }
    const again = vi.fn()
    const stopAgain = start(again)
    try {
      await new Promise((r) => setTimeout(r, 50))
      expect(said(again)).toBe(0)
    } finally {
      stopAgain()
    }
  })

  it('toasts one that arrives while the host runs, and stops listening when it stops', async () => {
    fake.view = indexView()
    const toast = vi.fn()
    const stop = start(toast)
    try {
      await vi.waitFor(() => expect(fake.listeners.size).toBeGreaterThan(0))
      fake.view = updating()
      fake.listeners.forEach((l) => l())
      await vi.waitFor(() => expect(said(toast)).toBe(1))
    } finally {
      stop()
    }
    expect(fake.listeners.size).toBe(0)
  })
})
