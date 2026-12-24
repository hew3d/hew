/**
 * The web side of the plugin list: its address, the cache, the view, the
 * blocks a fetch brings, the start check and the icons.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { RemoteFetchError } from '../library/remoteFetcher'
import { FakeDir, linkedChannels } from '../test/opfsFake'
import {
  COMMIT,
  GIT,
  HOUR,
  LIST_PATH,
  LIST_URL,
  STATE_PATH,
  cacheList,
  entry,
  fakeFetcher,
  fakeIndexWasm,
  fileUrl,
  listJson,
  listed,
  namedLocks,
  packageBytes,
  putAt,
  sha256,
} from './indexTestKit'
import { installedRow } from './indexViewKit'
import { PluginError } from './pluginError'
import { DEFAULT_PLUGIN_LIST_URL, installedStates, makePluginIndex, pluginListUrlFor, readCachedList, type PluginIndex } from './pluginIndex'
import { pluginFile, textAt, treeOf, type ManifestInput } from './testKit'
import type { Installed } from './types'
import { makeWebPluginStore, type WebPluginDeps, type WebPluginStore } from './webPluginStore'

vi.mock('../library/sourcesWasm', async () => (await import('./indexTestKit')).fakeSources)
vi.mock('../library/itemFiles', async () => {
  const { sha256 } = await import('./indexTestKit')
  return { sha256Hex: async (b: Uint8Array) => sha256(b) }
})
vi.mock('../wasm/loader', () => ({ loadKernel: async () => ({}) }))

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

const ID = 'com.example.one'
const V1 = packageBytes({ version: '1.0.0' })
const NOW = 100 * HOUR
const FOUR_MIB = 4 * 1024 * 1024

const ONE = entry(ID, [listed('1.0.0', V1)])
const PLAIN = listJson([ONE])
const WHOLE = { id: ID, reason: 'It deletes files.', link: 'https://example.com/a' }

function setup(over: Partial<WebPluginDeps> = {}) {
  const root = new FakeDir('opfs-root')
  const wasm = fakeIndexWasm()
  const fetcher = fakeFetcher()
  const locks = namedLocks()
  const clock = { at: NOW }
  let tokens = 0
  const deps: WebPluginDeps = {
    wasm: async () => wasm,
    opfsRoot: async () => root as unknown as FileSystemDirectoryHandle,
    channel: null,
    storage: null,
    now: () => clock.at,
    token: () => String(++tokens).padStart(32, '0'),
    hewVersion: () => '1.5.0',
    locks,
    fetcher,
    listUrl: LIST_URL,
    ...over,
  }
  const store = makeWebPluginStore(deps)
  /** Another tab: its own store and list object on the same files. */
  const tab = (): PluginIndex => makePluginIndex({ ...deps, store: makeWebPluginStore(deps) })
  return { root, wasm, fetcher, locks, clock, deps, store, index: makePluginIndex({ ...deps, store }), tab }
}

type Env = ReturnType<typeof setup>

async function install(store: WebPluginStore, over: ManifestInput = {}): Promise<void> {
  const staged = await store.stageFile(pluginFile(over))
  await store.commit(staged.token, true)
}

const recordOf = async (root: FakeDir, id = ID): Promise<Installed> =>
  JSON.parse((await textAt(root, `plugins/${id}/installed.json`)) as string) as Installed

/** An install from a file, its record then saying it came from the list. */
async function installFromList(env: Env, over: ManifestInput = {}): Promise<void> {
  await install(env.store, over)
  const id = over.id ?? ID
  const record = await recordOf(env.root, id)
  record.source = { kind: 'index', id, url: GIT }
  await putAt(env.root, `plugins/${id}/installed.json`, JSON.stringify(record))
}

const refusalOf = async (p: Promise<unknown>): Promise<string> => {
  try {
    await p
  } catch (e) {
    if (!(e instanceof PluginError)) throw e
    return e.refusal
  }
  return 'none'
}

const fetchedAtOnDisk = async (root: FakeDir): Promise<unknown> =>
  (JSON.parse((await textAt(root, STATE_PATH)) as string) as { fetchedAt: unknown }).fetchedAt

describe('the address', () => {
  it('is the catalog, unless the build says otherwise', () => {
    expect(DEFAULT_PLUGIN_LIST_URL).toBe('https://raw.githubusercontent.com/hew3d/catalog/data/plugin-list.json')
    expect(pluginListUrlFor({})).toBe(DEFAULT_PLUGIN_LIST_URL)
    expect(pluginListUrlFor({ VITE_HEW_PLUGIN_LIST_URL: ' https://x.example/l.json ' })).toBe('https://x.example/l.json')
    expect(pluginListUrlFor({ VITE_HEW_PLUGIN_LIST_URL: '' })).toBe('')
  })

  it('is read when no address is given', async () => {
    const env = setup({ listUrl: undefined })
    env.fetcher.served.set(DEFAULT_PLUGIN_LIST_URL, new TextEncoder().encode(PLAIN))
    await env.index.refresh()
    expect(env.fetcher.calls).toEqual([[DEFAULT_PLUGIN_LIST_URL, FOUR_MIB]])
  })
})

describe('when the list is off', () => {
  it.each([
    ['a strict build', (env: Env) => void (env.fetcher.on = false), {}],
    ['an empty address', () => undefined, { listUrl: '' }],
  ] as const)('says so in %s and makes no request', async (_name, turnOff, over) => {
    const env = setup(over)
    await installFromList(env)
    await cacheList(env.root, PLAIN, 0)
    turnOff(env)
    const off = { stale: false, state: 'off', plugins: [], installed: [], updates: 0 }
    expect(await env.index.view()).toEqual(off)
    expect(await env.index.refresh()).toEqual(off)
    await (await env.index.startCheck(true)).settled
    expect(env.fetcher.calls).toEqual([])
  })
})

describe('the view', () => {
  it('is "none" with nothing cached, and makes no request', async () => {
    const env = setup()
    const view = await env.index.view()
    expect(view).toMatchObject({ state: 'none', stale: false, plugins: [], installed: [], updates: 0 })
    expect(view).not.toHaveProperty('fetchedAt')
    expect(env.fetcher.calls).toEqual([])
  })

  it('describes the cached list against what is installed', async () => {
    const env = setup()
    await install(env.store, { id: 'com.example.file' })
    await installFromList(env, { id: 'com.example.listed', version: '0.9.0' })
    await install(env.store, { id: 'com.example.listed', version: '1.0.0' })
    await install(env.store, { id: 'com.example.off' })
    await env.store.setBlocked('com.example.off', { reason: 'bad' })
    await putAt(env.root, 'plugins/com.example.new/installed.json', JSON.stringify({ schema: 99 }))
    await installFromList(env)
    await cacheList(env.root, PLAIN, 7 * HOUR)
    const spy = vi.spyOn(env.wasm, 'plugin_list_view')

    const view = await env.index.view()
    expect(view).toMatchObject({ fetchedAt: 7 * HOUR, stale: false, state: 'ready' })
    expect(view.plugins.map((p) => p.id)).toEqual([ID])
    const [text, installed, running] = spy.mock.calls.at(-1) as [string, string, string]
    expect(text).toBe(PLAIN)
    expect(running).toBe('1.5.0')
    const rows = (JSON.parse(installed) as { id: string }[]).sort((a, b) => a.id.localeCompare(b.id))
    expect(rows).toMatchObject([
      { id: 'com.example.file', version: '1.0.0', source: 'file' },
      { id: 'com.example.listed', version: '1.0.0', source: 'file', previousVersion: '0.9.0' },
      { id: 'com.example.new', unreadable: true },
      { id: 'com.example.off', source: 'file', blocked: true },
      { id: ID, source: 'index' },
    ])
    expect(env.fetcher.calls).toEqual([])
  })
})

describe('the kept copy in the view input', () => {
  it('is the previousVersion when it is the newer one', () => {
    const row = installedRow('com.example.kept', 'Kept', { version: '1.0.0' }, { kept_newer_version: '2.0.0' })
    expect(installedStates([row])).toMatchObject([{ id: 'com.example.kept', version: '1.0.0', previousVersion: '2.0.0' }])
  })
})

describe('refresh', () => {
  const bytes = new TextEncoder().encode(PLAIN)

  it('fetches under the 4 MiB cap, caches what came and answers the view', async () => {
    const env = setup()
    env.fetcher.served.set(LIST_URL, bytes)
    const view = await env.index.refresh()
    expect(view).toMatchObject({ state: 'ready', stale: false, fetchedAt: NOW })
    expect(env.fetcher.calls).toEqual([[LIST_URL, FOUR_MIB]])
    expect(await textAt(env.root, LIST_PATH)).toBe(PLAIN)
    expect(await fetchedAtOnDisk(env.root)).toBe(NOW)
    // The cache is not taken for a plugin.
    expect(await env.store.list()).toEqual([])
    expect(await textAt(env.root, LIST_PATH)).toBe(PLAIN)
  })

  it('keeps the cache when the fetch fails, says it is stale, and recovers', async () => {
    const env = setup()
    await cacheList(env.root, PLAIN, HOUR)
    env.fetcher.served.set(LIST_URL, new RemoteFetchError('network'))
    expect(await refusalOf(env.index.refresh())).toBe('network')
    expect(await env.index.view()).toMatchObject({ state: 'ready', stale: true, fetchedAt: HOUR })
    expect(await textAt(env.root, LIST_PATH)).toBe(PLAIN)
    env.fetcher.served.set(LIST_URL, bytes)
    expect(await env.index.refresh()).toMatchObject({ stale: false, fetchedAt: NOW })
    expect(await env.index.view()).toMatchObject({ stale: false })
  })

  it('writes nothing when a first fetch fails', async () => {
    const env = setup()
    env.fetcher.served.set(LIST_URL, new RemoteFetchError('offline'))
    expect(await refusalOf(env.index.refresh())).toBe('offline')
    expect(treeOf(env.root)).toEqual([])
    expect(await env.index.view()).toMatchObject({ state: 'none' })
  })

  it.each([
    ['not JSON', new TextEncoder().encode('<html>')],
    ['over 4 MiB', new Uint8Array(FOUR_MIB + 1)],
  ])('refuses a list that is %s and keeps the cached one', async (_name, bad) => {
    const env = setup()
    await cacheList(env.root, PLAIN, HOUR)
    env.fetcher.served.set(LIST_URL, bad)
    expect(await refusalOf(env.index.refresh())).toBe('plugin_list_invalid')
    expect(await textAt(env.root, LIST_PATH)).toBe(PLAIN)
    expect(await fetchedAtOnDisk(env.root)).toBe(HOUR)
    expect((await env.index.view()).plugins).toHaveLength(1)
  })

  const serve = (env: Env, blocked: unknown[]) =>
    env.fetcher.served.set(LIST_URL, new TextEncoder().encode(listJson([ONE], blocked)))

  it('blocks a whole id, and lifts the block when the list drops it', async () => {
    const env = setup()
    await install(env.store)
    serve(env, [WHOLE])
    await env.index.refresh()
    expect((await recordOf(env.root)).blocked).toEqual({ reason: WHOLE.reason, link: WHOLE.link })
    serve(env, [])
    await env.index.refresh()
    expect(await recordOf(env.root)).not.toHaveProperty('blocked')
  })

  it('blocks the version a block names and no other', async () => {
    const env = setup()
    await install(env.store)
    serve(env, [{ id: ID, version: '2.0.0', reason: 'bad' }])
    await env.index.refresh()
    expect(await recordOf(env.root)).not.toHaveProperty('blocked')
    serve(env, [{ id: ID, version: '1.0.0', reason: 'bad' }])
    await env.index.refresh()
    expect((await recordOf(env.root)).blocked).toEqual({ reason: 'bad', version: '1.0.0' })
  })

  /** A copy installed from a folder: the web's developer folder (I43). */
  async function installFolderCopy(env: Env, over: ManifestInput = {}): Promise<void> {
    await install(env.store, over)
    const record = await recordOf(env.root)
    record.source = { kind: 'file', name: 'my-plugin', origin: 'folder' }
    await putAt(env.root, `plugins/${ID}/installed.json`, JSON.stringify(record))
  }

  it('never blocks a copy installed from a folder, and lifts a block it carries', async () => {
    const env = setup()
    await installFolderCopy(env)
    serve(env, [WHOLE])
    await env.index.refresh()
    expect(await recordOf(env.root)).not.toHaveProperty('blocked')
    await env.store.setBlocked(ID, { reason: 'old' })
    await env.index.startCheck(false)
    expect(await recordOf(env.root)).not.toHaveProperty('blocked')
  })

  it('tells the kernel that a folder copy is a developer folder', async () => {
    const env = setup()
    await installFolderCopy(env)
    expect(installedStates(await env.store.list())).toMatchObject([{ id: ID, source: 'dir', blocked: false }])
  })

  it('rolls back to a folder copy the list blocks', async () => {
    const env = setup()
    await installFolderCopy(env)
    await install(env.store, { version: '2.0.0' })
    await cacheList(env.root, listJson([ONE], [{ id: ID, version: '1.0.0', reason: 'bad' }]), NOW)
    await expect(env.store.rollback(ID)).resolves.toMatchObject({ version: '1.0.0' })
  })

  it('refuses a cached list whose `blocked` is null, as the kernel does', async () => {
    const env = setup()
    await cacheList(env.root, JSON.stringify({ hew: 1, plugins: [], blocked: null }), NOW)
    expect(await readCachedList(env.root as unknown as FileSystemDirectoryHandle)).toBeNull()
    await cacheList(env.root, JSON.stringify({ hew: 1, plugins: [] }), NOW)
    expect(await readCachedList(env.root as unknown as FileSystemDirectoryHandle)).toMatchObject({ blocked: [] })
  })

  it('tells this tab and others after any fetched list, and not after a failed one', async () => {
    const [a, b] = linkedChannels()
    const env = setup({ channel: a })
    await install(env.store)
    const heard = vi.fn()
    makeWebPluginStore({ ...env.deps, channel: b }).onChanged(heard)
    const here = vi.fn()
    env.store.onChanged(here)
    serve(env, [])
    await env.index.refresh()
    expect(heard).toHaveBeenCalledTimes(1)
    expect(here).toHaveBeenCalledTimes(1)
    env.fetcher.served.set(LIST_URL, new RemoteFetchError('network'))
    await expect(env.index.refresh()).rejects.toThrow()
    expect(heard).toHaveBeenCalledTimes(1)
    expect(here).toHaveBeenCalledTimes(1)
  })
})

describe('the start check', () => {
  const newer = listJson([ONE], [WHOLE])

  /** An index install, a cached list `age` old, and a newer list served. */
  async function aged(age: number, cached = PLAIN) {
    const env = setup()
    await installFromList(env)
    await cacheList(env.root, cached, NOW - age)
    env.fetcher.served.set(LIST_URL, new TextEncoder().encode(newer))
    return env
  }

  const run = async (index: PluginIndex, allowed = true) => (await index.startCheck(allowed)).settled

  it('applies the cached blocks before it resolves, with the setting off', async () => {
    const env = await aged(7 * HOUR, newer)
    await env.index.startCheck(false)
    expect((await recordOf(env.root)).blocked).toMatchObject({ reason: WHOLE.reason })
    expect(env.fetcher.calls).toEqual([])
  })

  it('lifts a block the cached list no longer holds', async () => {
    const env = await aged(HOUR)
    await env.store.setBlocked(ID, { reason: 'old' })
    await env.index.startCheck(false)
    expect(await recordOf(env.root)).not.toHaveProperty('blocked')
  })

  it('leaves a block alone with nothing cached', async () => {
    const env = setup()
    await install(env.store)
    await env.store.setBlocked(ID, { reason: 'old' })
    await run(env.index, false)
    expect((await recordOf(env.root)).blocked).toEqual({ reason: 'old' })
    expect(env.fetcher.calls).toEqual([])
  })

  it('fetches a list older than six hours once, and applies what it brings', async () => {
    const env = await aged(6 * HOUR + 60_000)
    await run(env.index)
    expect(env.fetcher.calls).toEqual([[LIST_URL, FOUR_MIB]])
    expect(await fetchedAtOnDisk(env.root)).toBe(NOW)
    expect((await recordOf(env.root)).blocked).toMatchObject({ reason: WHOLE.reason })
  })

  it('fetches with nothing cached', async () => {
    const env = setup()
    await installFromList(env)
    env.fetcher.served.set(LIST_URL, new TextEncoder().encode(PLAIN))
    await run(env.index)
    expect(env.fetcher.calls).toHaveLength(1)
  })

  it('makes no request for a list younger than six hours', async () => {
    const env = await aged(6 * HOUR - 60_000)
    await run(env.index)
    expect(env.fetcher.calls).toEqual([])
  })

  it('makes no request when nothing came from the list', async () => {
    const env = setup()
    await run(env.index)
    await install(env.store)
    await cacheList(env.root, PLAIN, 0)
    await run(env.tab())
    expect(env.fetcher.calls).toEqual([])
  })

  it('makes no request with the setting off', async () => {
    const env = await aged(7 * HOUR)
    await run(env.index, false)
    expect(env.fetcher.calls).toEqual([])
  })

  it('does not wait for the request', async () => {
    const env = await aged(7 * HOUR)
    let answer: (b: Uint8Array) => void = () => undefined
    const fetched = new Promise<Uint8Array>((r) => (answer = r))
    const fetchBytes = vi.fn(() => fetched)
    env.fetcher.fetchBytes = fetchBytes
    const check = await env.index.startCheck(true)
    expect(await recordOf(env.root)).not.toHaveProperty('blocked')
    await vi.waitFor(() => expect(fetchBytes).toHaveBeenCalledTimes(1))
    answer(new TextEncoder().encode(newer))
    await check.settled
    expect(await recordOf(env.root)).toHaveProperty('blocked')
  })

  it('settles, keeping the cache, when the request fails', async () => {
    const env = await aged(7 * HOUR)
    env.fetcher.served.set(LIST_URL, new RemoteFetchError('network'))
    await expect(run(env.index)).resolves.toBeUndefined()
    expect(await textAt(env.root, LIST_PATH)).toBe(PLAIN)
    expect(await env.index.view()).toMatchObject({ stale: true })
  })

  it('makes one request for two tabs that start together', async () => {
    const env = await aged(7 * HOUR)
    await Promise.all([run(env.tab()), run(env.tab())])
    expect(env.fetcher.calls).toHaveLength(1)
    expect(env.locks.log).toContain('hew-plugins-index')
  })

  it('runs once in a tab however often it is asked', async () => {
    const env = await aged(7 * HOUR)
    env.fetcher.served.set(LIST_URL, new RemoteFetchError('network'))
    await Promise.all([run(env.index), run(env.index)])
    await run(env.index)
    expect(env.fetcher.calls).toHaveLength(1)
  })
})

describe('icons', () => {
  const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3])
  const URL = fileUrl(GIT, 'icon.png', COMMIT)
  const CACHED = `plugins/.index/icons/${sha256(PNG)}.png`
  const withIcon = listJson([
    entry(ID, [listed('1.0.0', V1)], { icon: { path: 'icon.png', commit: COMMIT, sha256: sha256(PNG), bytes: PNG.length } }),
  ])

  afterEach(() => vi.restoreAllMocks())

  it('is fetched once, checked and cached', async () => {
    const env = setup()
    await cacheList(env.root, withIcon, NOW)
    env.fetcher.served.set(URL, PNG)
    expect(await env.index.icon(ID, true)).toEqual(PNG)
    expect(env.fetcher.calls).toEqual([[URL, PNG.length]])
    expect(treeOf(env.root)).toContain(CACHED)
    env.fetcher.served.delete(URL)
    expect(await env.index.icon(ID, true)).toEqual(PNG)
    expect(env.fetcher.calls).toHaveLength(1)
  })

  it('is not fetched without a press when the setting is off, and a cached one still shows', async () => {
    const env = setup()
    await cacheList(env.root, withIcon, NOW)
    env.fetcher.served.set(URL, PNG)
    expect(await env.index.icon(ID, false)).toBeNull()
    expect(env.fetcher.calls).toEqual([])
    expect(await env.index.icon(ID, true)).toEqual(PNG)
    expect(await env.index.icon(ID, false)).toEqual(PNG)
    expect(env.fetcher.calls).toHaveLength(1)
  })

  it('is nothing, and is not cached, when the bytes differ or cannot be had', async () => {
    const env = setup()
    await cacheList(env.root, withIcon, NOW)
    env.fetcher.served.set(URL, new Uint8Array([0, 1, 2, 3, 4, 5, 6]))
    expect(await env.index.icon(ID, true)).toBeNull()
    env.fetcher.served.set(URL, new RemoteFetchError('network'))
    expect(await env.index.icon(ID, true)).toBeNull()
    expect(treeOf(env.root)).not.toContain(CACHED)
  })

  it('is nothing, with no request, for a plugin without one', async () => {
    const env = setup()
    expect(await env.index.icon(ID, true)).toBeNull()
    await cacheList(env.root, PLAIN, NOW)
    expect(await env.index.icon(ID, true)).toBeNull()
    expect(await env.index.icon('com.example.none', true)).toBeNull()
    expect(env.fetcher.calls).toEqual([])
  })
})
