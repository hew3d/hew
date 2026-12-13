// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * The plugin host applies the plugin list's cached blocks before it reads
 * the plugins (INDEX-PLAN I41): `startPluginHost` calls the installer's
 * start check with the check-sources setting and waits for it before its
 * first `list()`, in a document window and in Shop Mode.
 */

import { afterEach, beforeAll, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import type { LiveBridgeDeps } from '../api/liveBridge'
import { setCheckSources } from '../settings/checkSources'
import type { PluginStoreAccess } from './storeAccess'

const fake = vi.hoisted(() => ({ check: null as unknown, list: null as unknown }))

vi.mock('./installer', async (original) => {
  const real = await original<typeof import('./installer')>()
  const check = (allowed: boolean): Promise<void> => (fake.check as (a: boolean) => Promise<void>)(allowed)
  return {
    ...real,
    startPluginListCheck: check,
    pluginInstaller: () => ({ ...real.makeWebInstaller({ wasm: async () => ({}) as never }), indexStartCheck: check }),
  }
})

vi.mock('./storeAccess', async (original) => {
  const real = await original<typeof import('./storeAccess')>()
  const store: PluginStoreAccess = {
    list: () => (fake.list as PluginStoreAccess['list'])(),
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
const tick = (): Promise<void> => new Promise((r) => setTimeout(r, 10))

describe.each([['a document window', undefined], ['Shop Mode', 'shop' as const]])('the start check in %s', (_, platform) => {
  let release: () => void = () => {}
  let check: ReturnType<typeof vi.fn>
  let list: ReturnType<typeof vi.fn>
  const start = (): (() => void) => startPluginHost({ bridge, toast: () => {}, harness: null, ...(platform === undefined ? {} : { platform }) })

  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    localStorage.clear()
    check = vi.fn(() => new Promise<void>((resolve) => (release = resolve)))
    list = vi.fn(async () => [])
    fake.check = check
    fake.list = list
  })
  afterEach(() => localStorage.clear())

  it('reads no plugin until the cached blocks are applied', async () => {
    const stop = start()
    try {
      await tick()
      expect(check).toHaveBeenCalledExactlyOnceWith(true)
      expect(list).not.toHaveBeenCalled()
      release()
      await vi.waitFor(() => expect(list).toHaveBeenCalled())
    } finally {
      stop()
    }
  })

  it('tells the check when the person turned checking off', async () => {
    setCheckSources(false)
    const stop = start()
    try {
      await tick()
      expect(check).toHaveBeenCalledExactlyOnceWith(false)
      release()
      await vi.waitFor(() => expect(list).toHaveBeenCalled())
    } finally {
      stop()
    }
  })

  it('reads nothing when the host stops while the check runs', async () => {
    const stop = start()
    await tick()
    stop()
    release()
    await tick()
    expect(list).not.toHaveBeenCalled()
  })
})
