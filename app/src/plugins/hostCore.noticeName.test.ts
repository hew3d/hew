// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings */
/**
 * The name a plugin's notices carry (M5, Fable). The tracked plugin's name
 * was made with `displayName(manifest)` and no language, so a plugin named
 * `{ "$t": "name" }` showed its id in "<name> stopped working". The notice
 * uses `pluginName(id, manifest.name, lang)` with the plugin's language at
 * the time the notice is made. A copy of the harness in
 * hostCore.labels.test.ts, with the plugin started at once and its realm
 * refusing to open, which stops it and makes the notice.
 */
/**
 * (Package W5e) The plugin's name in the host's own notices. Original header: the labels of a plugin's commands at registration (M5 Fable ruling A2, D36).
 * The host hands the kernel's registry the command list as JSON
 * (`scene.register_plugin_commands(id, json)`). The registry has no
 * catalogs, and the label it keeps is stored in the undo stack and in
 * recordings, so before the call the host replaces each command `label`
 * that is a `{ "$t": key }` with the plain string of the plugin's `en`
 * catalog, then its default catalog: a fixed chain, whatever Hew's language
 * or the plugin's override is. A key in neither stays the `$t` object. The
 * tracked manifest keeps its `$t` objects (menus resolve them by the
 * person's chain). The string is used as written.
 *
 * This file has a small harness of its own: only the host, a fake
 * contributions-free store with a `locales` folder, and a scene that records
 * the JSON of `register_plugin_commands`.
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { setBusy } from '../api/busyState'
import type { LiveBridgeDeps } from '../api/liveBridge'
import type { Scene } from '../wasm/loader'
import { createPluginHost, type HostEnv, type PluginHost } from './hostCore'
import type { PluginStorageBackend } from './storageBackend'
import type { PluginStoreAccess } from './storeAccess'
import type { Installed, Listed, PluginManifest } from './types'
import { PluginError } from './pluginError'

const ID = 'com.example.labels'

interface RegisteredCommand {
  id: string
  class: string
  summary: string
  label?: unknown
  [key: string]: unknown
}

const flush = async (n = 60): Promise<void> => {
  for (let i = 0; i < n; i++) await Promise.resolve()
  await new Promise((r) => setTimeout(r, 5))
  for (let i = 0; i < n; i++) await Promise.resolve()
}

const bytesOf = (text: string): ArrayBuffer => new TextEncoder().encode(text).buffer as ArrayBuffer

const installed = (): Installed => ({
  schema: 1,
  id: ID,
  version: '0.1.0',
  source: { kind: 'file', name: 'labels.hewplugin' },
  installed_at_ms: 0,
  grant: [],
  optional_granted: [],
  enabled: true,
  startup_allowed: true,
  data_version: 0,
})

function manifestOf(name: unknown, locales: { default: string; catalogs: string } | null = { default: 'en', catalogs: 'locales' }): PluginManifest {
  return {
    id: ID,
    name,
    version: '0.1.0',
    main: 'dist/background.js',
    permissions: [],
    activation: ['on_startup'],
    ...(locales === null ? {} : { locales }),
    contributes: { commands: [{ id: 'greet', class: 'read_only', summary: 'Greets.' }] },
  } as unknown as PluginManifest
}

const row = (manifest: PluginManifest): Listed => ({ kind: 'installed', installed: installed(), manifest, previous_version: null })

interface Kit {
  host: PluginHost
  /** The command lists handed to `register_plugin_commands`, in order. */
  registered: { id: string; commands: RegisteredCommand[] }[]
  /** The last list handed over for the plugin. */
  last(): RegisteredCommand[]
  /** Every catalog path the host read. */
  reads: string[]
  logs: string[]
  toasts: string[]
  list: Listed[]
}

/** Starts a host over one plugin, with Hew in `hew`, the files of its
 *  `locales` folder in `files` (a missing file does not exist) and the
 *  plugin's stored language override, if any. */
async function start(manifest: PluginManifest, files: Record<string, string>, opts: { hew?: string; override?: string; platform?: 'web' | 'shop' } = {}): Promise<Kit> {
  const registered: Kit['registered'] = []
  const reads: string[] = []
  const logs: string[] = []
  const toasts: string[] = []
  const list = [row(manifest)]
  const scene = new Proxy(
    {
      register_plugin_commands: vi.fn((id: string, json: string) => {
        registered.push({ id, commands: JSON.parse(json) as RegisteredCommand[] })
      }),
      unregister_plugin_commands: vi.fn(),
    } as Record<string, unknown>,
    {
      get(target, prop: string) {
        if (!(prop in target)) target[prop] = vi.fn(() => undefined)
        return target[prop]
      },
    },
  ) as unknown
  const store: PluginStoreAccess = {
    list: async () => list,
    readFile: async (_id, path) => {
      reads.push(path)
      if (!path.startsWith('locales/')) return bytesOf(path)
      const text = files[path.slice('locales/'.length)]
      if (text === undefined) throw new PluginError('io', `no such file: ${path}`)
      return bytesOf(text)
    },
    onChanged: () => () => {},
    onStorageChanged: () => () => {},
    onDevChanged: () => () => {},
  }
  const storage = {
    get: vi.fn(async (_id: string, key: string) => (key === 'hew.i18n.locale' ? (opts.override ?? null) : null)),
    set: vi.fn(async () => {}),
    delete: vi.fn(async () => {}),
    list: vi.fn(async () => []),
    docGet: vi.fn(async () => null),
    docSet: vi.fn(async () => {}),
    docDelete: vi.fn(async () => {}),
    docList: vi.fn(async () => []),
  } as unknown as PluginStorageBackend
  const bridge: LiveBridgeDeps = {
    getScene: () => scene as Scene,
    getViewportApi: () => null,
    reconcile: vi.fn(),
    reconcileVisibility: vi.fn(),
    reseedViewState: vi.fn(),
  }
  const env: HostEnv = {
    scene: () => scene as Scene,
    bridge,
    platform: opts.platform ?? 'web',
    store,
    storage,
    grantJson: (id: string, doc: string, names: string) => JSON.stringify({ ceiling: 'core', permissions: JSON.parse(names) as string[], plugin: id, app: null, document: doc }),
    openRealm: () => Promise.reject(new Error('no realm in this harness')),
    openSurface: () => Promise.reject(new Error('no surface in this harness')),
    toast: (m: string) => void toasts.push(m),
    log: (level: string, m: string) => logs.push(`${level}: ${m}`),
    locale: () => opts.hew ?? 'en',
    theme: () => 'dark',
  } as unknown as HostEnv
  const host = createPluginHost(env, { pingMs: 2_000, startMs: 10_000, storageDebounceMs: 20, sliceMs: 8 }, { now: () => 0, later: (fn) => queueMicrotask(fn) })
  await host.sync()
  await flush()
  return {
    host,
    registered,
    last: () => registered.filter((r) => r.id === ID).at(-1)?.commands ?? [],
    reads,
    logs,
    toasts,
    list,
  }
}



const catalog = (o: Record<string, string>): string => JSON.stringify(o)
const NAME = { $t: 'name' }

describe('the name in "<name> stopped working"', () => {
  let k: Kit | undefined
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
    k = undefined
  })
  afterEach(() => k?.host.dispose())
  const stopped = (kit: Kit): string => kit.toasts.find((t) => t.includes('stopped working')) ?? `(no such notice; toasts: ${JSON.stringify(kit.toasts)}; logs: ${kit.logs.join(' | ')})`

  it('names a $t-named plugin by its en catalog', async () => {
    k = await start(manifestOf(NAME), { 'en.json': catalog({ name: 'Part Labels' }) })
    expect(stopped(k)).toContain('Part Labels stopped working.')
    expect(stopped(k)).not.toContain(ID)
  })

  it('names it in German when the chain is German', async () => {
    k = await start(manifestOf(NAME, { default: 'en', catalogs: 'locales' }), { 'en.json': catalog({ name: 'Part Labels' }), 'de.json': catalog({ name: 'Teile-Etiketten' }) }, { hew: 'de' })
    expect(stopped(k)).toContain('Teile-Etiketten stopped working.')
  })

  it('follows the plugin language override', async () => {
    k = await start(manifestOf(NAME), { 'en.json': catalog({ name: 'Part Labels' }), 'fr.json': catalog({ name: 'Etiquettes' }) }, { override: 'fr' })
    expect(stopped(k)).toContain('Etiquettes stopped working.')
  })

  it('names it by its id when there is no catalog with the key', async () => {
    k = await start(manifestOf(NAME), {})
    expect(stopped(k)).toContain(`${ID} stopped working.`)
  })

  it('leaves a plain string name as it was', async () => {
    k = await start(manifestOf('Plain Name'), { 'en.json': catalog({ name: 'Part Labels' }) })
    expect(stopped(k)).toContain('Plain Name stopped working.')
  })

  it('uses the language at the time of the notice: the Shop wording too', async () => {
    k = await start(manifestOf(NAME), { 'en.json': catalog({ name: 'Part Labels' }) }, { platform: 'shop' })
    expect(stopped(k)).toContain('Part Labels stopped working. Reload the page')
  })
})
