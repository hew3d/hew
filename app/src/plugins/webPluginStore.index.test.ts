/**
 * The web store and the plugin list: staging a listed plugin, the three
 * record fields, blocks, and what a block refuses.
 */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { RemoteFetchError } from '../library/remoteFetcher'
import { FakeDir, linkedChannels } from '../test/opfsFake'
import {
  COMMIT,
  GIT,
  LIST_URL,
  WEB,
  cacheList,
  entry,
  fakeFetcher,
  fakeIndexWasm,
  fileUrl,
  listJson,
  listed,
  namedLocks,
  packageBytes,
  sha256,
} from './indexTestKit'
import { PluginError } from './pluginError'
import { pluginFile, textAt, treeOf, type ManifestInput } from './testKit'
import { blockOf, type Installed } from './types'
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
const V2 = packageBytes({ version: '2.0.0' })
const URL1 = fileUrl(GIT, 'dist/p-1.0.0.hewplugin', COMMIT)
const URL2 = fileUrl(GIT, 'dist/p-2.0.0.hewplugin', COMMIT)

function setup(over: Partial<WebPluginDeps> = {}) {
  const root = new FakeDir('opfs-root')
  const wasm = fakeIndexWasm()
  const fetcher = fakeFetcher()
  let tokens = 0
  const deps: WebPluginDeps = {
    wasm: async () => wasm,
    opfsRoot: async () => root as unknown as FileSystemDirectoryHandle,
    channel: null,
    storage: null,
    now: () => 1_000,
    token: () => String(++tokens).padStart(32, '0'),
    hewVersion: () => '1.5.0',
    locks: namedLocks(),
    fetcher,
    listUrl: LIST_URL,
    ...over,
  }
  return { root, wasm, fetcher, deps, store: makeWebPluginStore(deps) }
}

type Env = ReturnType<typeof setup>

/** A list of version 1.0.0 of `ID`, cached, with its package served. */
async function offered(env: Env, versions = [listed('1.0.0', V1)], source = GIT, blocked: unknown[] = []) {
  await cacheList(env.root, listJson([entry(ID, versions, { source })], blocked), 1_000)
  env.fetcher.served.set(URL1, V1)
  env.fetcher.served.set(URL2, V2)
}

const cacheBlocks = (env: Env, blocked: unknown[]) => cacheList(env.root, listJson([], blocked), 1_000)

async function install(store: WebPluginStore, over: ManifestInput = {}, extra: Record<string, string> = {}): Promise<Installed> {
  const staged = await store.stageFile(pluginFile(over, extra))
  const record = await store.commit(staged.token, true)
  if (record === null) throw new Error('expected an install')
  return record
}

async function installListed(store: WebPluginStore, version = '1.0.0'): Promise<Installed> {
  const staged = await store.stageIndex(ID, version)
  const record = await store.commit(staged.token, true)
  if (record === null) throw new Error('expected an install')
  return record
}

const recordOf = async (root: FakeDir, id = ID): Promise<Installed> =>
  JSON.parse((await textAt(root, `plugins/${id}/installed.json`)) as string) as Installed

/** The refusal name of a call, and its text. */
async function refused(p: Promise<unknown>): Promise<{ name: string; text: string }> {
  try {
    await p
  } catch (e) {
    if (!(e instanceof PluginError)) throw e
    return { name: e.refusal, text: e.message }
  }
  return { name: 'none', text: '' }
}

const installedFiles = (root: FakeDir) => treeOf(root).filter((p) => !p.startsWith('plugins/.index/'))

function folder(version: string): FileSystemDirectoryHandle {
  const root = new FakeDir('my-plugin')
  const bytes = new TextEncoder()
  root.files.set('hew-plugin.json', {
    bytes: bytes.encode(JSON.stringify({ manifest: 1, id: ID, name: 'One', version, api: 1, main: 'bg.js', permissions: [] })),
    mtime: 1,
  })
  root.files.set('bg.js', { bytes: bytes.encode('// bg'), mtime: 1 })
  return root as unknown as FileSystemDirectoryHandle
}

describe('staging a listed plugin', () => {
  it('fetches the pinned file, capped at its size, and installs it as from the list', async () => {
    const env = setup()
    await offered(env)
    const stage = vi.spyOn(env.wasm, 'plugin_list_stage')
    const consent = vi.spyOn(env.wasm, 'plugin_consent')
    const staged = await env.store.stageIndex(ID, '1.0.0')
    expect(env.fetcher.calls).toEqual([[URL1, V1.length]])
    expect(stage.mock.calls[0].slice(2)).toEqual(['1.5.0', ID, '1.0.0'])
    expect(JSON.parse(consent.mock.calls[0][1])).toEqual({ kind: 'index', id: ID, url: GIT })
    expect(staged.consent.version).toBe('1.0.0')
    // Nothing is written before the answer.
    expect(installedFiles(env.root)).toEqual([])
    const record = await env.store.commit(staged.token, true)
    expect(record).toMatchObject({
      id: ID,
      version: '1.0.0',
      source: { kind: 'index', id: ID, url: GIT },
      package_sha256: sha256(V1),
      index_commit: COMMIT,
    })
    expect(await recordOf(env.root)).toEqual(record)
    expect(await textAt(env.root, `plugins/${ID}/files/dist/background.js`)).toBe('// background')
  })

  it('pins a web source by hash alone', async () => {
    const env = setup()
    await offered(env, [listed('1.0.0', V1, { commit: undefined })], WEB)
    env.fetcher.served.set(fileUrl(WEB, 'dist/p-1.0.0.hewplugin'), V1)
    const record = await installListed(env.store)
    expect(record.source).toEqual({ kind: 'index', id: ID, url: WEB })
    expect(record.package_sha256).toBe(sha256(V1))
    expect(record).not.toHaveProperty('index_commit')
  })

  it('stages the offered version when the row showed another', async () => {
    const env = setup()
    await offered(env, [listed('2.0.0', V2)])
    const staged = await env.store.stageIndex(ID, '1.0.0')
    expect(staged.consent.version).toBe('2.0.0')
    expect(env.fetcher.calls).toEqual([[URL2, V2.length]])
  })

  it('refuses what the list no longer offers, without a request', async () => {
    const env = setup()
    expect((await refused(env.store.stageIndex(ID, '1.0.0'))).name).toBe('install_not_on_list')
    await cacheList(env.root, listJson([]), 1_000)
    expect((await refused(env.store.stageIndex(ID, '1.0.0'))).name).toBe('install_not_on_list')
    await offered(env, [listed('1.0.0', V1)], GIT, [{ id: ID, reason: 'It deletes files.' }])
    const blocked = await refused(env.store.stageIndex(ID, '1.0.0'))
    expect(blocked.name).toBe('install_blocked')
    expect(blocked.text).toContain('It deletes files.')
    expect(env.fetcher.calls).toEqual([])
    expect(installedFiles(env.root)).toEqual([])
  })

  it('says the version is gone for a 404 or 410, and names other fetch failures', async () => {
    const env = setup()
    await offered(env)
    for (const [answer, name] of [
      [new RemoteFetchError('http_status', 404), 'install_not_on_list'],
      [new RemoteFetchError('http_status', 410), 'install_not_on_list'],
      [new RemoteFetchError('http_status', 500), 'http_status'],
      [new RemoteFetchError('network'), 'network'],
      [new RemoteFetchError('rate_limited'), 'rate_limited'],
    ] as const) {
      env.fetcher.served.set(URL1, answer)
      expect((await refused(env.store.stageIndex(ID, '1.0.0'))).name, `${answer.code} ${answer.status}`).toBe(name)
    }
    expect(installedFiles(env.root)).toEqual([])
  })

  it('refuses bytes that differ in content or length', async () => {
    const env = setup()
    await offered(env)
    const flipped = new Uint8Array(V1)
    flipped[40] ^= 1
    for (const bytes of [flipped, V1.slice(0, -1), new Uint8Array([...V1, 0])]) {
      env.fetcher.served.set(URL1, bytes)
      expect((await refused(env.store.stageIndex(ID, '1.0.0'))).name, `${bytes.length}`).toBe('install_hash_mismatch')
    }
    expect(installedFiles(env.root)).toEqual([])
  })

  it('refuses a package whose manifest is not the listed id and version', async () => {
    const env = setup()
    for (const other of [packageBytes({ version: '1.0.1' }), packageBytes({ id: 'com.example.two' })]) {
      await offered(env, [listed('1.0.0', other)])
      env.fetcher.served.set(URL1, other)
      expect((await refused(env.store.stageIndex(ID, '1.0.0'))).name).toBe('install_entry_mismatch')
    }
    expect(installedFiles(env.root)).toEqual([])
  })

  it('updates a listed install and keeps the version before', async () => {
    const env = setup()
    await offered(env)
    await installListed(env.store)
    await offered(env, [listed('2.0.0', V2)])
    expect(await installListed(env.store, '2.0.0')).toMatchObject({ version: '2.0.0', package_sha256: sha256(V2) })
    expect((await env.store.list())[0]).toMatchObject({ previous_version: '1.0.0' })
  })
})

describe('the origin fields of a record', () => {
  it('records a file by its hash, and a folder by nothing', async () => {
    const env = setup()
    const file = pluginFile()
    const hash = sha256(new Uint8Array(await file.arrayBuffer()))
    const staged = await env.store.stageFile(file)
    const record = (await env.store.commit(staged.token, true)) as Installed
    expect(record.package_sha256).toBe(hash)
    expect(record).not.toHaveProperty('index_commit')

    const copied = await env.store.stageFolder(folder('2.0.0'))
    const next = (await env.store.commit(copied.token, true)) as Installed
    expect(next).not.toHaveProperty('package_sha256')
    expect(next).not.toHaveProperty('index_commit')
  })

  it('never carries the origin or a block over to the next version', async () => {
    const env = setup()
    await offered(env)
    await installListed(env.store)
    await env.store.setBlocked(ID, { reason: 'bad' })
    await cacheList(env.root, listJson([]), 1_000)
    const record = await install(env.store, { version: '2.0.0' })
    expect(record.source).toMatchObject({ kind: 'file' })
    expect(record).not.toHaveProperty('index_commit')
    expect(record).not.toHaveProperty('blocked')
    expect(record.package_sha256).not.toBe(sha256(V1))
    expect(await recordOf(env.root)).toEqual(record)
  })
})

describe('a block on the record', () => {
  it('is written, read back and cleared, and says whether anything changed', async () => {
    const env = setup()
    await install(env.store)
    const block = { reason: 'It deletes files.', link: 'https://example.com/a', version: '1.0.0' }
    expect(await env.store.setBlocked(ID, block)).toBe(true)
    expect((await recordOf(env.root)).blocked).toEqual(block)
    expect(blockOf(await recordOf(env.root))).toEqual(block)
    expect(await env.store.setBlocked(ID, block)).toBe(false)
    expect(await env.store.setBlocked(ID, null)).toBe(true)
    expect(await recordOf(env.root)).not.toHaveProperty('blocked')
    expect(blockOf(await recordOf(env.root))).toBeNull()
    expect(await env.store.setBlocked(ID, null)).toBe(false)
    expect((await refused(env.store.setBlocked('com.example.none', block))).name).toBe('not_installed')
  })

  it('is still a block when the field is damaged', async () => {
    const env = setup()
    const record = await install(env.store)
    expect(blockOf({ ...record, blocked: true })).toEqual({ reason: '' })
  })

  it('tells other tabs only when the record changed', async () => {
    const [a, b] = linkedChannels()
    const env = setup({ channel: a })
    await install(env.store)
    const other = makeWebPluginStore({ ...env.deps, channel: b })
    const heard = vi.fn()
    other.onChanged(heard)
    await env.store.setBlocked(ID, { reason: 'bad' })
    expect(heard).toHaveBeenCalledTimes(1)
    await env.store.setBlocked(ID, { reason: 'bad' })
    expect(heard).toHaveBeenCalledTimes(1)
  })

  it('refuses turning on and a grant change, and allows turning off and removing', async () => {
    const env = setup()
    await install(env.store, { optionalPermissions: ['files'] })
    await env.store.setBlocked(ID, { reason: 'It deletes files.' })
    expect(await env.store.setEnabled(ID, false)).toEqual([])
    const on = await refused(env.store.setEnabled(ID, true))
    expect(on.name).toBe('install_blocked')
    expect(on.text).toContain('It deletes files.')
    expect((await refused(env.store.setGrant(ID, ['model.read'], ['files']))).name).toBe('install_blocked')
    expect(await recordOf(env.root)).toMatchObject({ enabled: false, optional_granted: [] })
    await env.store.uninstall(ID)
    expect(await env.store.list()).toEqual([])
  })

  it('does not make a waiting install stale, applied or lifted', async () => {
    const env = setup()
    await install(env.store)
    const applied = await env.store.stageFile(pluginFile({ version: '2.0.0' }))
    await env.store.setBlocked(ID, { reason: 'bad' })
    const second = (await env.store.commit(applied.token, true)) as Installed
    expect(second.version).toBe('2.0.0')
    expect(second).not.toHaveProperty('blocked')

    await env.store.setBlocked(ID, { reason: 'bad' })
    const lifted = await env.store.stageFile(pluginFile({ version: '3.0.0' }))
    await env.store.setBlocked(ID, null)
    expect(await env.store.commit(lifted.token, true)).toMatchObject({ version: '3.0.0' })
  })
})

describe('what the cached list blocks', () => {
  it('refuses a file of a blocked id, whatever its version, installed or not', async () => {
    const env = setup()
    await cacheBlocks(env, [{ id: ID, reason: 'It deletes files.' }])
    const got = await refused(env.store.stageFile(pluginFile({ version: '9.0.0' })))
    expect(got.name).toBe('install_blocked')
    expect(got.text).toContain('It deletes files.')
    expect(installedFiles(env.root)).toEqual([])
    // Another plugin is not affected.
    await install(env.store, { id: 'com.example.two' })
  })

  it('refuses a file of a blocked version only', async () => {
    const env = setup()
    await cacheBlocks(env, [{ id: ID, version: '2.0.0', reason: 'bad' }])
    await install(env.store, { version: '1.0.0' })
    expect((await refused(env.store.stageFile(pluginFile({ version: '2.0.0' })))).name).toBe('install_blocked')
    expect((await recordOf(env.root)).version).toBe('1.0.0')
    await install(env.store, { version: '3.0.0' })
  })

  it('does not check a folder copy', async () => {
    const env = setup()
    await cacheBlocks(env, [{ id: ID, reason: 'bad' }])
    const staged = await env.store.stageFolder(folder('1.0.0'))
    expect(await env.store.commit(staged.token, true)).toMatchObject({ version: '1.0.0' })
  })

  it('refuses a rollback to a blocked version and changes nothing', async () => {
    const env = setup()
    await install(env.store, { version: '1.0.0' })
    await install(env.store, { version: '2.0.0' })
    await cacheBlocks(env, [{ id: ID, version: '1.0.0', reason: 'It deletes files.' }])
    const got = await refused(env.store.rollback(ID))
    expect(got.name).toBe('install_blocked')
    expect(got.text).toContain('It deletes files.')
    expect((await recordOf(env.root)).version).toBe('2.0.0')
    expect((await env.store.list())[0]).toMatchObject({ previous_version: '1.0.0' })
  })

  it('says on the row that the version a roll back would bring is blocked, until it is not', async () => {
    const env = setup()
    await install(env.store, { version: '1.0.0' })
    await install(env.store, { version: '2.0.0' })
    const reason = async () => ((await env.store.list())[0] as { rollback_block?: unknown }).rollback_block ?? null
    expect(await reason()).toBeNull()
    await cacheBlocks(env, [{ id: ID, version: '1.0.0', reason: 'bad' }])
    expect(await reason()).toEqual({ reason: 'blocked' })
    await cacheBlocks(env, [])
    expect(await reason()).toBeNull()
  })

  it('says on the row that the newer kept version is blocked, and refuses it', async () => {
    const env = setup()
    await install(env.store, { version: '1.0.0' })
    await install(env.store, { version: '2.0.0' })
    await env.store.rollback(ID)
    const row = async () => (await env.store.list())[0] as { kept_newer_version?: string | null; rollback_block?: unknown }
    expect((await row()).rollback_block ?? null).toBeNull()
    await cacheBlocks(env, [{ id: ID, version: '2.0.0', reason: 'bad' }])
    expect((await row()).kept_newer_version).toBe('2.0.0')
    expect((await row()).rollback_block).toEqual({ reason: 'blocked' })
    expect((await refused(env.store.rollback(ID))).name).toBe('install_blocked')
  })

  it('rolls back from a blocked version to one that is not, and carries no block', async () => {
    const env = setup()
    await install(env.store, { version: '1.0.0' })
    await install(env.store, { version: '2.0.0' })
    await cacheBlocks(env, [{ id: ID, version: '2.0.0', reason: 'bad' }])
    await env.store.setBlocked(ID, { reason: 'bad', version: '2.0.0' })
    const back = await env.store.rollback(ID)
    expect(back.version).toBe('1.0.0')
    expect(back).not.toHaveProperty('blocked')
  })

  it('brings no old block back with the version it restores', async () => {
    const env = setup()
    await install(env.store, { version: '1.0.0' })
    await env.store.setBlocked(ID, { reason: 'bad', version: '1.0.0' })
    await install(env.store, { version: '2.0.0' })
    // The block has since been lifted from the list.
    await cacheList(env.root, listJson([]), 1_000)
    expect(await env.store.rollback(ID)).not.toHaveProperty('blocked')
  })
})
