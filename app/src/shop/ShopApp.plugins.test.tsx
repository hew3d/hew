// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data and the sheet's English copy. */
// Shop Mode's Plugins row, its sheet and the update dot: INDEX-PLAN I53, I55.
// Uses the real `plugins/loaderRoots.ts` seam; the plugin host and the
// installer are stand-ins.

import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

const control = vi.hoisted(() => ({ updates: 0 }))

// A host that only hands Shop one contributed settings row.
vi.mock('./usePluginHost', async () => {
  const { useEffect, useRef } = await import('react')
  const row = { kind: 'item', id: 'plugin:com.example.x:y', label: 'Contributed row', pluginName: 'X', icon: null, enabled: true, title: null }
  const ui = { subscribe: () => () => {}, revision: () => 0, view: () => ({ roots: { 'shop.settings': [row], 'shop.document': [] }, toolbars: [] }), run: async () => 'ran' }
  return {
    useShopPluginHost: (opts: { onPluginUi?: (u: unknown) => void }) => {
      const given = useRef(opts.onPluginUi)
      useEffect(() => {
        given.current?.(ui)
      }, [])
      return { noteOpened: () => {} }
    },
  }
})
vi.mock('../plugins/installer', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../plugins/installer')>()
  const inst = {
    tier: 'web',
    list: async () => [],
    onChanged: () => () => {},
    iconUrl: async () => null,
    indexView: async () => ({ fetchedAt: Date.now(), stale: false, state: 'ready', plugins: [], installed: [], updates: control.updates }),
    indexRefresh: async () => ({ fetchedAt: Date.now(), stale: false, state: 'ready', plugins: [], installed: [], updates: control.updates }),
    indexIcon: async () => null,
  }
  return { ...actual, pluginInstaller: () => inst, startPluginListCheck: async () => {} }
})
vi.mock('../wasm/loader', () => {
  const scene = new Proxy(
    {},
    { get: (_, p) => (p === 'then' ? undefined : () => (p === 'scenes_json' ? '[]' : String(p).endsWith('_ids') ? new BigUint64Array() : undefined)) },
  )
  return { loadKernel: vi.fn(() => Promise.resolve({ version: () => '0.1.0-test', newScene: () => scene })) }
})
vi.mock('../viewport/Viewport', () => ({ default: vi.fn(() => null) }))
vi.mock('../io/recents', () => ({ listRecents: vi.fn(async () => []), recordRecent: vi.fn(async () => undefined) }))

import { shopPluginManager } from '../plugins/loaderRoots'
import { ShopApp } from './ShopApp'

const DOT = '[data-plugin-update-dot]'
const size = { w: window.innerWidth, h: window.innerHeight }

function stubWindowSize(w: number, h: number) {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: w })
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: h })
}

beforeEach(() => {
  localStorage.clear()
  control.updates = 0
  stubWindowSize(390, 844)
})
afterEach(() => {
  cleanup()
  localStorage.clear()
  stubWindowSize(size.w, size.h)
})

async function load(updates = 0) {
  control.updates = updates
  localStorage.setItem('hew.plugin.updates', String(updates))
  render(<ShopApp />)
  await waitFor(() => screen.getByRole('button', { name: /^open a model…$/i }))
}

const gear = () => screen.getByRole('button', { name: 'Settings' })

async function openMenu() {
  fireEvent.click(gear())
  return screen.findByTestId('shop-settings-panel')
}

const pluginsRow = (panel: HTMLElement) => within(panel).findByRole('button', { name: /^Plugins/ })

describe('Shop Mode’s Plugins row and sheet (I55)', () => {

  it.each([
    ['portrait', 390, 844],
    ['landscape', 844, 390],
  ])('is in the settings menu ahead of the plugins’ own rows, in %s', async (_, w, h) => {
    stubWindowSize(w, h)
    await load()
    const panel = await openMenu()
    const row = await pluginsRow(panel)
    const contributed = await within(panel).findByRole('button', { name: /Contributed row/ })
    expect(row.compareDocumentPosition(contributed) & Node.DOCUMENT_POSITION_FOLLOWING).not.toBe(0)
  })

  it('opens the sheet in place of the menu, and the sheet closes', async () => {
    await load()
    fireEvent.click(await pluginsRow(await openMenu()))
    const sheet = await screen.findByTestId('shop-plugins-sheet')
    expect(screen.queryByTestId('shop-settings-panel')).toBeNull()
    expect(await within(sheet).findByRole('region', { name: 'Get plugins' })).toBeInTheDocument()
    fireEvent.click(within(sheet).getByRole('button', { name: 'Close plugins' }))
    await waitFor(() => expect(screen.queryByTestId('shop-plugins-sheet')).toBeNull())
  })
})

describe('the update dot in Shop (I53)', () => {

  it('is on the menu button and on the Plugins row while an update waits', async () => {
    await load(1)
    await waitFor(() => expect(gear().querySelector(DOT)).not.toBeNull())
    expect(document.querySelectorAll(DOT)).toHaveLength(1)
    expect(gear()).toHaveTextContent('')
    const row = await pluginsRow(await openMenu())
    await waitFor(() => expect(row.querySelector(DOT)).not.toBeNull())
    expect(row).toHaveTextContent(/^Plugins$/)
    expect(document.querySelectorAll(DOT)).toHaveLength(1)
  })

  it('is absent with no update, and follows what another window writes', async () => {
    await load(0)
    // The seam must be there, or an absent dot says nothing.
    await pluginsRow(await openMenu())
    expect(document.querySelector(DOT)).toBeNull()
    fireEvent.click(screen.getByTestId('shop-settings-scrim'))
    const written = (n: number) =>
      act(() => {
        localStorage.setItem('hew.plugin.updates', String(n))
        window.dispatchEvent(new StorageEvent('storage', { key: 'hew.plugin.updates', newValue: String(n) }))
      })
    written(2)
    await waitFor(() => expect(gear().querySelector(DOT)).not.toBeNull())
    written(0)
    await waitFor(() => expect(document.querySelector(DOT)).toBeNull())
  })
})
