/**
 * The web plugin store when something changes under a consent sheet or a
 * row control: each test forces the race and expects the store to adapt.
 */

import { beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { FakeDir, linkedChannels } from '../test/opfsFake'
import { fakeWasm, pluginFile } from './testKit'
import { makeWebPluginStore, type WebPluginStore } from './webPluginStore'
import type { PluginError } from './pluginError'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

const TTL = 10 * 60 * 1000
const ID = 'com.example.one'

/** A tab: its own store over `root`, with a clock the test moves. */
function tab(over: { root?: FakeDir; channel?: BroadcastChannel } = {}) {
  const root = over.root ?? new FakeDir('opfs-root')
  const clock = { at: 1_000 }
  let tail: Promise<unknown> = Promise.resolve()
  let tokens = 0
  const store = makeWebPluginStore({
    wasm: async () => fakeWasm(),
    opfsRoot: async () => root as unknown as FileSystemDirectoryHandle,
    channel: over.channel ?? null,
    storage: null,
    now: () => clock.at,
    token: () => String(++tokens).padStart(32, '0'),
    hewVersion: () => '1.5.0',
    locks: {
      request<T>(_name: string, callback: () => Promise<T>): Promise<T> {
        const run = tail.then(callback)
        tail = run.catch(() => undefined)
        return run
      },
    },
  })
  return { root, store, clock }
}

async function install(store: WebPluginStore, over = {}) {
  const staged = await store.stageFile(pluginFile(over))
  return store.commit(staged.token, true)
}

const refusal = async (p: Promise<unknown>): Promise<string> => {
  try {
    await p
  } catch (e) {
    return (e as PluginError).refusal
  }
  return 'none'
}

describe('a pending install held by its sheet', () => {
  it('never expires', async () => {
    const { store, clock } = tab()
    const staged = await store.stageFile(pluginFile())
    expect(await store.holdPending(staged.token)).toBe(true)
    // No further hold is needed, however late the answer comes.
    clock.at += 100 * TTL
    expect((await store.commit(staged.token, true))?.id).toBe(ID)
  })

  it('is not held for a token that is unknown or already too old', async () => {
    const { store, clock } = tab()
    expect(await store.holdPending('0'.repeat(32))).toBe(false)
    const staged = await store.stageFile(pluginFile())
    clock.at += TTL + 1
    expect(await store.holdPending(staged.token)).toBe(false)
  })

  it('is gone once a newer stage of the same plugin replaces it', async () => {
    const { store } = tab()
    const older = await store.stageFile(pluginFile({ version: '1.0.0' }))
    expect(await store.holdPending(older.token)).toBe(true)
    const newer = await store.stageFile(pluginFile({ version: '1.1.0' }))
    expect(await store.holdPending(older.token)).toBe(false)
    expect(await store.holdPending(newer.token)).toBe(true)
  })
})

describe('another tab changes the plugin while a sheet is open', () => {
  it('tells this tab, and holding then says no', async () => {
    const [chanA, chanB] = linkedChannels()
    const a = tab({ channel: chanA })
    const b = tab({ root: a.root, channel: chanB })
    let told = 0
    a.store.onChanged(() => told++)
    const changes: [string, () => Promise<unknown>][] = [
      ['installed', () => install(b.store, { version: '1.0.0' })],
      ['turned off', () => b.store.setEnabled(ID, false)],
      ['removed', () => b.store.uninstall(ID)],
    ]
    for (const [what, change] of changes) {
      const staged = await a.store.stageFile(pluginFile({ version: '2.0.0' }))
      expect(await a.store.holdPending(staged.token), what).toBe(true)
      const before = told
      await change()
      expect(told, what).toBeGreaterThan(before)
      expect(await a.store.holdPending(staged.token), what).toBe(false)
      // Pressed in the instant before the sheet learned: nothing installs.
      expect(await refusal(a.store.commit(staged.token, true)), what).toBe('pending_stale')
    }
    expect(await a.store.list()).toEqual([])
  })

  it('leaves a pending install of another plugin alone', async () => {
    const a = tab()
    const staged = await a.store.stageFile(pluginFile())
    await install(tab({ root: a.root }).store, { id: 'com.example.x' })
    expect(await a.store.holdPending(staged.token)).toBe(true)
  })
})

describe('a control on a plugin removed elsewhere', () => {
  it('uninstalls successfully', async () => {
    const a = tab()
    await install(a.store)
    await tab({ root: a.root }).store.uninstall(ID)
    await expect(a.store.uninstall(ID)).resolves.toBeUndefined()
    expect(await a.store.list()).toEqual([])
  })
})
