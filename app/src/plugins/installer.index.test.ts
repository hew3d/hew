/** The two installers' plugin list calls. */

import { beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { FakeDir } from '../test/opfsFake'
import {
  COMMIT,
  GIT,
  LIST_URL,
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
import { makeDesktopInstaller, makeWebInstaller } from './installer'
import { pluginFile } from './testKit'

vi.mock('../library/sourcesWasm', async () => (await import('./indexTestKit')).fakeSources)
vi.mock('../library/itemFiles', async () => {
  const { sha256 } = await import('./indexTestKit')
  return { sha256Hex: async (b: Uint8Array) => sha256(b) }
})
vi.mock('../wasm/loader', () => ({ loadKernel: async () => ({}) }))

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

const ID = 'com.example.one'

describe('desktop installer', () => {
  const setup = () => {
    const calls: [string, unknown][] = []
    const answers = new Map<string, unknown>()
    const invoke = vi.fn(async (command: string, args?: Record<string, unknown>) => {
      calls.push([command, args])
      const a = answers.get(command)
      if (a instanceof Error) throw a
      return a
    })
    return { calls, answers, installer: makeDesktopInstaller({ invoke: invoke as never }) }
  }

  it('hands the shell an id and a version and nothing else', async () => {
    const { calls, answers, installer } = setup()
    const view = { stale: false, state: 'none', plugins: [], installed: [], updates: 0 }
    answers.set('plugin_index_view', view)
    answers.set('plugin_index_refresh', view)
    answers.set('plugin_stage_index', { token: 't', consent: {} })
    expect(await installer.indexView()).toEqual(view)
    expect(await installer.indexRefresh()).toEqual(view)
    expect(await installer.stageIndex(ID, '1.0.0')).toEqual({ token: 't', consent: {} })
    expect(calls).toEqual([
      ['plugin_index_view', undefined],
      ['plugin_index_refresh', undefined],
      ['plugin_stage_index', { id: ID, version: '1.0.0' }],
    ])
  })

  it('names the shell\'s refusals', async () => {
    const { answers, installer } = setup()
    answers.set('plugin_index_refresh', new Error('plugin_list_invalid: Hew could not read the plugin list.'))
    answers.set('plugin_stage_index', new Error('install_not_on_list: This version is no longer available.'))
    await expect(installer.indexRefresh()).rejects.toMatchObject({ refusal: 'plugin_list_invalid' })
    await expect(installer.stageIndex(ID, '1.0.0')).rejects.toMatchObject({ refusal: 'install_not_on_list' })
  })

  it('reports why a refresh failed and passes the shell\'s view on as it is', async () => {
    const { answers, installer } = setup()
    // The shell refuses an unreachable list with its cause, cache or no
    // cache, as the browser does.
    answers.set('plugin_index_refresh', new Error('http_status: The server answered 503.'))
    await expect(installer.indexRefresh()).rejects.toMatchObject({
      refusal: 'http_status',
      message: expect.stringContaining('The server answered 503.'),
    })
    // A view it answers is a list it reached; another request may have
    // failed meanwhile, which the view's stale line shows.
    const view = { stale: true, state: 'ready', plugins: [], installed: [], updates: 0, fetchedAt: 1 }
    answers.set('plugin_index_refresh', view)
    expect(await installer.indexRefresh()).toEqual(view)
  })

  it('turns an icon\'s bytes into a blob URL, and none into null', async () => {
    const { calls, answers, installer } = setup()
    answers.set('plugin_index_icon', new Uint8Array([0x89, 0x50, 0x4e, 0x47]).buffer)
    expect(await installer.indexIcon(ID, true)).toMatch(/^blob:/)
    expect(calls).toEqual([['plugin_index_icon', { id: ID, fetch: true }]])
    answers.set('plugin_index_icon', null)
    expect(await installer.indexIcon(ID, true)).toBeNull()
    answers.set('plugin_index_icon', new Error('network: no'))
    expect(await installer.indexIcon(ID, true)).toBeNull()
  })
})

describe('web installer', () => {
  const V1 = packageBytes()
  const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47])
  const text = listJson([
    entry(ID, [listed('1.0.0', V1)], { icon: { path: 'icon.png', commit: COMMIT, sha256: sha256(PNG), bytes: PNG.length } }),
  ])

  function setup() {
    const root = new FakeDir('opfs-root')
    const fetcher = fakeFetcher()
    const wasm = fakeIndexWasm()
    fetcher.served.set(LIST_URL, new TextEncoder().encode(text))
    fetcher.served.set(fileUrl(GIT, 'icon.png', COMMIT), PNG)
    fetcher.served.set(fileUrl(GIT, 'dist/p-1.0.0.hewplugin', COMMIT), V1)
    const installer = makeWebInstaller({
      wasm: async () => wasm,
      opfsRoot: async () => root as unknown as FileSystemDirectoryHandle,
      channel: null,
      storage: null,
      now: () => 5_000,
      hewVersion: () => '1.5.0',
      locks: namedLocks(),
      fetcher,
      listUrl: LIST_URL,
    })
    return { root, fetcher, installer }
  }

  it('refreshes, shows the icon and installs a listed plugin', async () => {
    const { installer } = setup()
    expect(await installer.indexView()).toMatchObject({ state: 'none' })
    expect(await installer.indexRefresh()).toMatchObject({ state: 'ready', fetchedAt: 5_000 })
    expect(await installer.indexIcon(ID, true)).toMatch(/^blob:/)
    const staged = await installer.stageIndex(ID, '1.0.0')
    expect(await installer.commit(staged.token, true)).toMatchObject({ source: { kind: 'index', id: ID, url: GIT } })
  })

  it('tells its own listeners when a fetch blocks a plugin', async () => {
    const { root, fetcher, installer } = setup()
    const staged = await installer.stageFile(pluginFile())
    await installer.commit(staged.token, true)
    await cacheList(root, text, 0)
    fetcher.served.set(LIST_URL, new TextEncoder().encode(listJson([], [{ id: ID, reason: 'bad' }])))
    const heard = vi.fn()
    installer.onChanged(heard)
    await installer.indexRefresh()
    expect(heard).toHaveBeenCalled()
    await expect(installer.setEnabled(ID, true)).rejects.toMatchObject({ refusal: 'install_blocked' })
  })
})
