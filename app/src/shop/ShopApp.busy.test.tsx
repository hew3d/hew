/**
 * Shop Mode while a plugin command holds the document (lost-actions D19, with
 * the classes of D2, D22 and D23): the busy notice with Cancel, and every
 * control that opens another document, saves, prints or exports disabled with
 * the reason. The measurement box's blocked state is not covered here.
 *
 * Shop is mounted over the real compiled kernel; the Viewport is not.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from '../wasm/pkg/wasm_api.js'
import { setBusy } from '../api/busyState'
import { expectOff, hold, REASON, release } from '../test/busyKit'

const fx = vi.hoisted(() => ({
  bytes: new Uint8Array() as Uint8Array,
  openAny: null as unknown as ReturnType<typeof import('vitest').vi.fn>,
}))

vi.mock('../wasm/loader', () => ({
  loadKernel: async () => ({ version, newScene: () => new Scene() }),
}))
vi.mock('../viewport/Viewport', () => ({ default: () => null }))
vi.mock('./arQuickLook', () => ({ isArQuickLookCandidate: () => true, launchArQuickLook: vi.fn() }))
vi.mock('../io/fileHost', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../io/fileHost')>()),
  makeFileHost: () => ({ openAny: (fx.openAny = fx.openAny ?? vi.fn(async () => null)) }),
}))
vi.mock('../io/recents', () => ({
  listRecents: async () => [{ id: 'r1', name: 'Bench.hew', bytes: fx.bytes, timestamp: 0, source: 'open' }],
  recordRecent: async () => undefined,
}))

import { ShopApp } from './ShopApp'

beforeAll(async () => {
  const here = dirname(fileURLToPath(import.meta.url))
  await init({ module_or_path: await readFile(resolve(here, '../wasm/pkg/wasm_api_bg.wasm')) })
  const source = new Scene()
  const sketch = source.begin_ground_sketch()
  const ring = [[0, 0], [1, 0], [1, 1], [0, 1], [0, 0]]
  for (let i = 0; i < 4; i++) {
    source.sketch_add_segment(sketch, ring[i][0], ring[i][1], 0, ring[i + 1][0], ring[i + 1][1], 0)
  }
  source.extrude_region(sketch, source.sketch_regions(sketch)[0], 1)
  fx.bytes = source.save()
})

beforeEach(() => {
  localStorage.clear()
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 390 })
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: 844 })
  fx.openAny?.mockClear()
})

afterEach(() => {
  act(() => setBusy(null))
  window.location.hash = ''
  vi.unstubAllGlobals()
})

/** Shop with the kernel ready and nothing open. */
async function boot(): Promise<void> {
  render(<ShopApp />)
  await screen.findByRole('button', { name: /^open a model…$/i }, { timeout: 15_000 })
  await screen.findByText('Bench.hew')
}

/** Shop with a model open. */
async function opened(): Promise<void> {
  await boot()
  await waitFor(() => expect(window.__hew_shop_test?.isReady()).toBe(true))
  act(() => void expect(window.__hew_shop_test!.load(Array.from(fx.bytes))).toBe(true))
  await waitFor(() => expect(screen.queryByRole('button', { name: /^open a model…$/i })).toBeNull())
}

const openDocumentMenu = (): HTMLElement => {
  fireEvent.click(screen.getByRole('button', { name: /^document menu/i }))
  return screen.getByTestId('shop-document-panel')
}

const MENU_ROWS = [
  'Open…',
  'Open from desktop…',
  'Recent models…',
  'Save a copy (.hew)',
  'Print…',
  'View in AR…',
]

describe('document_busy: Shop Mode', () => {
  it('shows the busy notice at once, with a working Cancel, and takes it down after', async () => {
    await opened()
    expect(screen.queryByTestId('busy-notice')).toBeNull()
    const cancel = vi.fn()
    act(() => setBusy({ plugin: 'com.example.parts', pluginName: 'Parts Lists', label: 'Cut list', startedAt: 0, cancel }))
    const notice = screen.getByTestId('busy-notice')
    expect(notice).toHaveTextContent('Cut list is working…')
    fireEvent.click(within(notice).getByRole('button', { name: 'Cancel' }))
    expect(cancel).toHaveBeenCalledOnce()
    release()
    expect(screen.queryByTestId('busy-notice')).toBeNull()
  })

  it.each(MENU_ROWS)('document menu: %s is disabled with the reason', async (label) => {
    await opened()
    hold()
    expectOff(within(openDocumentMenu()).getByRole('button', { name: label }))
  })

  it('a document menu already open greys when busy begins and frees when it ends', async () => {
    await opened()
    const panel = openDocumentMenu()
    const rows = MENU_ROWS.map((name) => within(panel).getByRole('button', { name }))
    hold()
    for (const row of rows) {
      expectOff(row)
      fireEvent.click(row)
    }
    expect(fx.openAny?.mock.calls ?? []).toHaveLength(0)
    release()
    for (const row of rows) {
      expect(row).not.toBeDisabled()
      expect(row.getAttribute('title') ?? '').not.toContain(REASON)
    }
  })

  it('a recent-models sheet already open: its rows are disabled with the reason', async () => {
    await opened()
    fireEvent.click(within(openDocumentMenu()).getByRole('button', { name: 'Recent models…' }))
    const row = await screen.findByRole('button', { name: /bench\.hew/i })
    hold()
    expectOff(row)
    release()
    expect(row).not.toBeDisabled()
  })

  it('empty state: both open buttons and the recent rows are disabled with the reason', async () => {
    await boot()
    const open = screen.getByRole('button', { name: /^open a model…$/i })
    const desktop = screen.getByRole('button', { name: /^from your desktop…$/i })
    const recent = screen.getByRole('button', { name: /bench\.hew/i })
    hold()
    for (const b of [open, desktop, recent]) {
      expectOff(b)
      fireEvent.click(b)
    }
    // Nothing opened and no picker came up: the empty state is still there.
    expect(fx.openAny?.mock.calls ?? []).toHaveLength(0)
    expect(open).toBeInTheDocument()
    release()
    for (const b of [open, desktop, recent]) expect(b).not.toBeDisabled()
  })

  it('a received link: Open is disabled with the reason, Cancel is not', async () => {
    const fetched = vi.fn(() => new Promise<Response>(() => {}))
    vi.stubGlobal('fetch', fetched)
    window.location.hash = `#recv=${'a'.repeat(22)}.${'k'.repeat(43)}.Bench`
    await boot()
    const sheet = await screen.findByRole('dialog', { name: 'Open shared model?' })
    const open = within(sheet).getByRole('button', { name: 'Open' })
    hold()
    expectOff(open)
    fireEvent.click(open)
    expect(fetched).not.toHaveBeenCalled()
    expect(sheet).toBeInTheDocument()
    expect(within(sheet).getByRole('button', { name: 'Cancel' })).not.toBeDisabled()
  })
})
