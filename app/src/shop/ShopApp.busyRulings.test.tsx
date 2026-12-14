/**
 * Fable's rulings on lost actions, batch 1, Q4c: in Shop Mode the picker and
 * the scan control are disabled while a plugin command holds the document
 * and queue nothing. Only a received link whose load began before busy
 * started, or one that arrives from outside, waits and loads when the
 * command ends (as D22's outside opens do).
 *
 * Shop is mounted over the real compiled kernel; the Viewport is not.
 */
import { readFile } from 'node:fs/promises'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import init, { Scene, version } from '../wasm/pkg/wasm_api.js'
import { getBusyPulse } from '../api/busyState'
import { encrypt, generateKey, toBase64Url } from '../io/shareCrypto'
import { expectOff, hold, release } from '../test/busyKit'

const fx = vi.hoisted(() => ({
  bytes: new Uint8Array() as Uint8Array,
  openAny: vi.fn(),
  decoded: null as null | ((p: { token: string; key: string; name: string }) => void),
}))

vi.mock('../wasm/loader', () => ({
  loadKernel: async () => ({ version, newScene: () => new Scene() }),
}))
vi.mock('../viewport/Viewport', () => ({ default: () => null }))
vi.mock('./arQuickLook', () => ({ isArQuickLookCandidate: () => true, launchArQuickLook: vi.fn() }))
vi.mock('../io/fileHost', async (importOriginal) => ({
  ...(await importOriginal<typeof import('../io/fileHost')>()),
  makeFileHost: () => ({ openAny: (...a: unknown[]) => fx.openAny(...a) }),
}))
vi.mock('../io/recents', () => ({
  listRecents: async () => [],
  recordRecent: async () => undefined,
}))
// The scanner's camera is not under test: the sheet hands its decode to the app.
vi.mock('./ScanSheet', () => ({
  ScanSheet: (p: { open: boolean; onDecoded: (x: { token: string; key: string; name: string }) => void }) => {
    fx.decoded = p.onDecoded
    return p.open ? <div role="dialog" aria-label="Scan sheet" /> : null
  },
}))

import { ShopApp } from './ShopApp'

const TOKEN = 'a'.repeat(22)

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
  fx.openAny.mockReset()
  fx.decoded = null
})

afterEach(() => {
  release()
  window.location.hash = ''
  vi.unstubAllGlobals()
})

const openButton = () => screen.queryByRole('button', { name: /^open a model…$/i })
const settle = (ms = 80) => act(() => new Promise<void>((r) => setTimeout(r, ms)))

async function boot(): Promise<void> {
  render(<ShopApp />)
  await screen.findByRole('button', { name: /^open a model…$/i }, { timeout: 15_000 })
  await waitFor(() => expect(window.__hew_shop_test?.isReady()).toBe(true))
}

/** A relay answer carrying the fixture model, under a fresh key. */
async function relayAnswer(): Promise<{ key: string; response: () => Response }> {
  const key = generateKey()
  const ciphertext = await encrypt(key, fx.bytes)
  return { key: toBase64Url(key), response: () => new Response(ciphertext.buffer as ArrayBuffer, { status: 200 }) }
}

describe('Q4c: the picker and the scan control queue nothing while busy', () => {
  it('both controls are disabled with the reason and do nothing when pressed', async () => {
    await boot()
    const open = screen.getByRole('button', { name: /^open a model…$/i })
    const scan = screen.getByRole('button', { name: /^from your desktop…$/i })
    hold()
    for (const b of [open, scan]) {
      expectOff(b)
      fireEvent.click(b)
    }
    expect(fx.openAny).not.toHaveBeenCalled()
    expect(screen.queryByRole('dialog', { name: 'Scan sheet' })).toBeNull()
    release()
    await settle()
    // Nothing was queued behind the disabled controls.
    expect(fx.openAny).not.toHaveBeenCalled()
    expect(screen.queryByRole('dialog', { name: 'Scan sheet' })).toBeNull()
  })

  it('a pick that comes back while busy loads nothing, now or when the command ends', async () => {
    let finishPick!: (v: unknown) => void
    fx.openAny.mockReturnValue(new Promise((r) => (finishPick = r)))
    await boot()
    fireEvent.click(screen.getByRole('button', { name: /^open a model…$/i }))
    await waitFor(() => expect(fx.openAny).toHaveBeenCalledTimes(1))
    hold()
    const pulses = getBusyPulse()
    await act(async () => finishPick({ kind: 'hew', name: 'Bench.hew', bytes: fx.bytes }))
    await settle()
    expect(openButton()).not.toBeNull()
    release()
    await settle()
    // The ruling: the picker queues nothing. (Today `whenFree` holds the
    // pick and loads it here.)
    expect(openButton()).not.toBeNull()
    // And the person is told: the attempt reached the floor and pulsed.
    expect(getBusyPulse()).toBeGreaterThan(pulses)
  })

  it('a scan decoded while busy fetches nothing, loads nothing, and pulses', async () => {
    const fetched = vi.fn()
    vi.stubGlobal('fetch', fetched)
    await boot()
    fireEvent.click(screen.getByRole('button', { name: /^from your desktop…$/i }))
    await screen.findByRole('dialog', { name: 'Scan sheet' })
    hold()
    const pulses = getBusyPulse()
    await act(async () => fx.decoded?.({ token: TOKEN, key: 'k'.repeat(43), name: 'Bench' }))
    await settle()
    expect(fetched).not.toHaveBeenCalled()
    expect(getBusyPulse()).toBeGreaterThan(pulses)
    release()
    await settle()
    expect(fetched).not.toHaveBeenCalled()
    expect(openButton()).not.toBeNull()
  })
})

describe('Q4c: a received link may wait', () => {
  it('a link confirmed before busy began loads when the command ends', async () => {
    const { key, response } = await relayAnswer()
    let answer!: (r: Response) => void
    vi.stubGlobal('fetch', vi.fn(() => new Promise<Response>((r) => (answer = r))))
    window.location.hash = `#recv=${TOKEN}.${key}.Bench`
    await boot()
    const sheet = await screen.findByRole('dialog', { name: 'Open shared model?' })
    fireEvent.click(within(sheet).getByRole('button', { name: 'Open' }))
    await waitFor(() => expect(fetch).toHaveBeenCalledTimes(1))
    hold()
    await act(async () => answer(response()))
    await settle()
    // Held: not loaded while the command runs.
    expect(openButton()).not.toBeNull()
    release()
    await waitFor(() => expect(openButton()).toBeNull())
  })

  it('a link that arrives while busy waits behind a disabled Open and loads once it is free', async () => {
    const { key, response } = await relayAnswer()
    const fetched = vi.fn(async () => response())
    vi.stubGlobal('fetch', fetched)
    hold()
    window.location.hash = `#recv=${TOKEN}.${key}.Bench`
    render(<ShopApp />)
    const sheet = await screen.findByRole('dialog', { name: 'Open shared model?' }, { timeout: 15_000 })
    const open = within(sheet).getByRole('button', { name: 'Open' })
    expectOff(open)
    fireEvent.click(open)
    expect(fetched).not.toHaveBeenCalled()
    release()
    expect(open).not.toBeDisabled()
    fireEvent.click(open)
    await waitFor(() => expect(fetched).toHaveBeenCalledTimes(1))
    await waitFor(() => expect(screen.queryByRole('button', { name: /^open a model…$/i })).toBeNull())
  })
})
