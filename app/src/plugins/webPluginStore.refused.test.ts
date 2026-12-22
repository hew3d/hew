// @vitest-environment jsdom
/**
 * The web store and the manifest lines Hew never acts on, through the real
 * compiled kernel: a package holding one is refused when staged, and an
 * installed copy an earlier build left holding one still lists and rolls
 * back. The manifests are the desktop store's fixtures.
 */

import { readdirSync, readFileSync } from 'node:fs'
import { join } from 'node:path'
import { beforeAll, beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { previewBuild } from '../preview/build'
import { FakeDir } from '../test/opfsFake'
import { PluginError } from './pluginError'
import { pluginFile, textAt } from './testKit'
import type { Installed } from './types'
import { makeWebPluginStore, type PluginWasm, type WebPluginStore } from './webPluginStore'

const ID = 'com.example.fixture'
const FIXTURES = join(process.cwd(), '../crates/plugin-host/tests/fixtures/refused')

const cases = readdirSync(FIXTURES)
  .filter((f) => f.endsWith('.json'))
  .sort()
  .map((f) => ({
    name: f.slice(0, -'.json'.length),
    manifest: JSON.parse(readFileSync(join(FIXTURES, f), 'utf8')) as Record<string, unknown>,
    error: readFileSync(join(FIXTURES, f.replace(/\.json$/, '.error')), 'utf8')
      .trim(),
  }))

type Kernel = typeof import('../wasm/pkg/wasm_api.js')
let kernel: Kernel

beforeAll(async () => {
  if (!previewBuild) return
  kernel = await import('../wasm/pkg/wasm_api.js')
  await kernel.default({ module_or_path: readFileSync(join(process.cwd(), 'src/wasm/pkg/wasm_api_bg.wasm')) })
})

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

function setup() {
  const root = new FakeDir('opfs-root')
  let tokens = 0
  const store = makeWebPluginStore({
    wasm: async () => kernel as unknown as PluginWasm,
    opfsRoot: async () => root as unknown as FileSystemDirectoryHandle,
    channel: null,
    storage: null,
    token: () => String(++tokens).padStart(32, '0'),
    locks: { request: (_name, callback) => callback() },
    hewVersion: () => '1.5.0',
  })
  return { root, store }
}

const packageOf = (manifest: Record<string, unknown>, version: string) => pluginFile({ ...manifest, version })

async function install(store: WebPluginStore, version: string): Promise<void> {
  const staged = await store.stageFile(pluginFile({ id: ID, version }))
  expect(await store.commit(staged.token, true)).not.toBeNull()
}

function dirAt(root: FakeDir, path: string): FakeDir {
  return path.split('/').reduce((dir, part) => {
    const next = dir.dirs.get(part)
    if (next === undefined) throw new Error(`no ${path}`)
    return next
  }, root)
}

function put(dir: FakeDir, name: string, text: string): void {
  dir.files.set(name, { bytes: new TextEncoder().encode(text), mtime: 0 })
}

/** Makes the copy at `path` what an earlier build left behind. */
async function leaveBehind(
  root: FakeDir,
  path: string,
  manifest: Record<string, unknown>,
  grant: string[] = ['model.read'],
  optional: string[] = [],
): Promise<void> {
  const dir = dirAt(root, path)
  put(dir, 'hew-plugin.json', JSON.stringify(manifest))
  put(dirAt(dir, 'files'), 'hew-plugin.json', JSON.stringify(manifest))
  const record = JSON.parse((await textAt(root, `${path}/installed.json`)) as string) as Installed
  put(dir, 'installed.json', JSON.stringify({ ...record, grant, optional_granted: optional }))
}

const refusalOf = async (p: Promise<unknown>): Promise<string> => {
  try {
    await p
  } catch (e) {
    return (e as PluginError).refusal
  }
  return 'none'
}

async function only(store: WebPluginStore) {
  const rows = await store.list()
  expect(rows).toHaveLength(1)
  const [row] = rows
  if (row.kind !== 'installed') throw new Error(`unreadable: ${row.reason}`)
  return row
}

describe('manifest lines Hew never acts on, in the web store', () => {
  it('has every fixture', () => expect(cases).toHaveLength(12))

  it.each(cases)('refuses a package holding $name and writes nothing', async ({ manifest, error }) => {
    const { root, store } = setup()
    expect(await refusalOf(store.stageFile(packageOf(manifest, '1.0.0')))).toBe(error)
    expect(root.dirs.size).toBe(0)
  })

  it.each(cases)('keeps an installed copy holding $name readable, and rolls it back', async ({ manifest }) => {
    const { root, store } = setup()
    await install(store, '1.0.0')
    await install(store, '2.0.0')
    await leaveBehind(root, `plugins/${ID}`, { ...manifest, version: '2.0.0' })
    await leaveBehind(root, `plugins/${ID}/previous`, { ...manifest, version: '1.0.0' })
    expect((await only(store)).previous_version).toBe('1.0.0')
    expect((await store.rollback(ID)).version).toBe('1.0.0')
    expect((await only(store)).installed.version).toBe('1.0.0')
    expect((await store.rollback(ID)).version).toBe('2.0.0')
  })

  it.each(cases)('refuses an update still holding $name, and the installed copy stays', async ({ manifest, error }) => {
    const { root, store } = setup()
    await install(store, '1.0.0')
    await leaveBehind(root, `plugins/${ID}`, { ...manifest, version: '1.0.0' })
    expect(await refusalOf(store.stageFile(packageOf(manifest, '2.0.0')))).toBe(error)
    expect((await only(store)).installed.version).toBe('1.0.0')
  })

  it('drops a stored network grant when the record is read', async () => {
    const { root, store } = setup()
    await install(store, '1.0.0')
    await install(store, '2.0.0')
    const manifest = {
      manifest: 1,
      id: ID,
      name: 'Fixture',
      api: 1,
      main: 'dist/background.js',
      permissions: ['model.read', 'network:api.example.com'],
      optionalPermissions: ['view', 'network:opt.example.com'],
    }
    const grant = ['model.read', 'network:api.example.com']
    const optional = ['view', 'network:opt.example.com']
    await leaveBehind(root, `plugins/${ID}`, { ...manifest, version: '2.0.0' }, grant, optional)
    await leaveBehind(root, `plugins/${ID}/previous`, { ...manifest, version: '1.0.0' }, grant, optional)

    const { installed } = await only(store)
    expect(installed.grant).toEqual(['model.read'])
    expect(installed.optional_granted).toEqual(['view'])
    const back = await store.rollback(ID)
    expect(back.grant).toEqual(['model.read'])
    expect(back.optional_granted).toEqual(['view'])
  })
})
