// @vitest-environment jsdom
/* oxlint-disable lingui/no-unlocalized-strings */
/**
 * The labels of a plugin's commands at registration (M5 Fable ruling A2, D36).
 * The host hands the kernel's registry the command list as JSON
 * (`scene.register_plugin_commands(id, json)`). The registry has no
 * catalogs, and the label it keeps is stored in the undo stack and in
 * recordings, so before the call the host replaces each command `label`
 * that is a `{ "$t": key }` with the plain string of the plugin's `en`
 * catalog, then its default catalog: a fixed chain, whatever Hew's language
 * or the plugin's override is. A key in neither stays the `$t` object. The
 * tracked manifest keeps its `$t` objects (menus resolve them by the
 * person's chain). The string is cleaned and capped like a manifest label
 * (64 characters); one that is empty once cleaned stays the `$t` object.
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
  startup_allowed: false,
  data_version: 0,
})

function manifestOf(commands: unknown[], locales: { default: string; catalogs: string } | null = { default: 'en', catalogs: 'locales' }): PluginManifest {
  return {
    id: ID,
    name: 'Labels',
    version: '0.1.0',
    main: 'dist/background.js',
    permissions: [],
    activation: ['on_command'],
    ...(locales === null ? {} : { locales }),
    contributes: { commands },
  } as unknown as PluginManifest
}

const row = (manifest: PluginManifest): Listed => ({ kind: 'installed', installed: installed(), manifest, previous_version: null })

const cmd = (id: string, over: Record<string, unknown> = {}) => ({ id, class: 'mutating', summary: `The ${id} command.`, ...over })

interface Kit {
  host: PluginHost
  /** The command lists handed to `register_plugin_commands`, in order. */
  registered: { id: string; commands: RegisteredCommand[] }[]
  /** The last list handed over for the plugin. */
  last(): RegisteredCommand[]
  /** Every catalog path the host read. */
  reads: string[]
  logs: string[]
  list: Listed[]
  /** What the host published, in order. */
  published: { langs: Map<string, { chain: string[] }> }[]
}

/** Starts a host over one plugin, with Hew in `hew`, the files of its
 *  `locales` folder in `files` (a missing file does not exist) and the
 *  plugin's stored language override, if any. */
async function start(
  manifest: PluginManifest,
  files: Record<string, string>,
  opts: { hew?: string; override?: string; locale?: () => string; onRead?: (path: string) => void } = {},
): Promise<Kit> {
  const published: Kit['published'] = []
  const contributions = new Proxy({ publish: (v: Kit['published'][number]) => published.push(v) } as Record<string, unknown>, {
    get(target, prop: string) {
      if (!(prop in target)) target[prop] = vi.fn(() => undefined)
      return target[prop]
    },
  })
  const registered: Kit['registered'] = []
  const reads: string[] = []
  const logs: string[] = []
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
      opts.onRead?.(path)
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
    platform: 'web',
    store,
    storage,
    grantJson: (id: string, doc: string, names: string) => JSON.stringify({ ceiling: 'core', permissions: JSON.parse(names) as string[], plugin: id, app: null, document: doc }),
    openRealm: () => Promise.reject(new Error('no realm in this harness')),
    openSurface: () => Promise.reject(new Error('no surface in this harness')),
    toast: () => {},
    log: (level: string, m: string) => logs.push(`${level}: ${m}`),
    locale: opts.locale ?? (() => opts.hew ?? 'en'),
    theme: () => 'dark',
    contributions,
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
    list,
    published,
  }
}

const catalog = (o: Record<string, string>): string => JSON.stringify(o)
const labelOf = (k: Kit, id = 'greet'): unknown => k.last().find((c) => c.id === id)?.label

describe('the labels of plugin commands at registration (Fable A2)', () => {
  let k: Kit | undefined
  beforeEach((ctx) => {
    requiresPreview(ctx, 'plugins')
    setBusy(null)
    k = undefined
  })
  afterEach(() => k?.host.dispose())

  it('hands the registry the English string of a $t label from the en catalog', async () => {
    k = await start(manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })]), { 'en.json': catalog({ 'cmd.greet': 'Say hello' }) })
    expect(labelOf(k)).toBe('Say hello')
    // Nothing else of the command changes.
    expect(k.last()[0]).toMatchObject({ id: 'greet', class: 'mutating', summary: 'The greet command.' })
  })

  it('uses the en catalog before the default catalog', async () => {
    k = await start(
      manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })], { default: 'de', catalogs: 'locales' }),
      { 'en.json': catalog({ 'cmd.greet': 'Say hello' }), 'de.json': catalog({ 'cmd.greet': 'Hallo sagen' }) },
    )
    expect(labelOf(k)).toBe('Say hello')
  })

  it('falls to the default catalog when there is no en catalog (default de gives the German string)', async () => {
    k = await start(manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })], { default: 'de', catalogs: 'locales' }), { 'de.json': catalog({ 'cmd.greet': 'Hallo sagen' }) })
    expect(labelOf(k)).toBe('Hallo sagen')
  })

  it('falls to the default catalog for a key the en catalog lacks', async () => {
    k = await start(
      manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })], { default: 'de', catalogs: 'locales' }),
      { 'en.json': catalog({ other: 'Other' }), 'de.json': catalog({ 'cmd.greet': 'Hallo sagen' }) },
    )
    expect(labelOf(k)).toBe('Hallo sagen')
  })

  it('leaves a key found in neither catalog as the $t object', async () => {
    k = await start(
      manifestOf([cmd('greet', { label: { $t: 'cmd.missing' } })], { default: 'de', catalogs: 'locales' }),
      { 'en.json': catalog({ other: 'Other' }), 'de.json': catalog({ other: 'Anderes' }) },
    )
    expect(labelOf(k)).toEqual({ $t: 'cmd.missing' })
    // A plugin with no catalogs at all, too.
    k.host.dispose()
    k = await start(manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })], null), {})
    expect(labelOf(k)).toEqual({ $t: 'cmd.greet' })
  })

  it("is English with Hew in German: the person's chain does not include en, and en is still read", async () => {
    k = await start(
      manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })], { default: 'de', catalogs: 'locales' }),
      { 'en.json': catalog({ 'cmd.greet': 'Say hello' }), 'de.json': catalog({ 'cmd.greet': 'Hallo sagen' }) },
      { hew: 'de' },
    )
    expect(k.reads).toContain('locales/en.json')
    expect(labelOf(k)).toBe('Say hello')
  })

  it("is the default catalog's string with Hew in French and the default catalog not in the chain", async () => {
    k = await start(
      manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })], { default: 'de', catalogs: 'locales' }),
      { 'de.json': catalog({ 'cmd.greet': 'Hallo sagen' }), 'fr.json': catalog({ 'cmd.greet': 'Dire bonjour' }) },
      { hew: 'fr' },
    )
    expect(labelOf(k)).toBe('Hallo sagen')
  })

  it("does not follow the plugin's own language override", async () => {
    k = await start(
      manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })]),
      { 'en.json': catalog({ 'cmd.greet': 'Say hello' }), 'fr.json': catalog({ 'cmd.greet': 'Dire bonjour' }) },
      { override: 'fr', hew: 'fr' },
    )
    expect(labelOf(k)).toBe('Say hello')
  })

  it('substitutes into a copy: the tracked manifest keeps its $t objects', async () => {
    const manifest = manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })])
    const before = structuredClone(manifest)
    k = await start(manifest, { 'en.json': catalog({ 'cmd.greet': 'Say hello' }) })
    // The registered label was changed, so this is not vacuous.
    expect(labelOf(k)).toBe('Say hello')
    expect(manifest).toEqual(before)
    expect((k.list[0] as Extract<Listed, { kind: 'installed' }>).manifest).toEqual(before)
    expect(JSON.stringify(manifest.contributes)).toContain('"$t":"cmd.greet"')
  })

  it('leaves a plain string label and a by-locale label as they are', async () => {
    k = await start(
      manifestOf([
        cmd('plain', { label: 'Plain label' }),
        cmd('bylocale', { label: { en: 'English label', de: 'Deutsch' } }),
        cmd('nolabel'),
        cmd('greet', { label: { $t: 'cmd.greet' } }),
      ]),
      { 'en.json': catalog({ 'cmd.greet': 'Say hello' }) },
    )
    expect(labelOf(k, 'plain')).toBe('Plain label')
    expect(labelOf(k, 'bylocale')).toEqual({ en: 'English label', de: 'Deutsch' })
    expect(k.last().find((c) => c.id === 'nolabel')).not.toHaveProperty('label')
    expect(labelOf(k)).toBe('Say hello')
  })

  it('uses the string as written: no message-format processing', async () => {
    k = await start(manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })]), { 'en.json': catalog({ 'cmd.greet': 'Rename {name} to \'{x}\' #' }) })
    expect(labelOf(k)).toBe("Rename {name} to '{x}' #")
  })

  it('ignores a catalog that fails its shape check and goes on to the next, and registration still happens', async () => {
    k = await start(
      manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } }), cmd('other')], { default: 'de', catalogs: 'locales' }),
      { 'en.json': '["not", "an", "object"]', 'de.json': catalog({ 'cmd.greet': 'Hallo sagen' }) },
    )
    expect(k.last().map((c) => c.id)).toEqual(['greet', 'other'])
    expect(labelOf(k)).toBe('Hallo sagen')
  })

  it('leaves the $t object when every catalog is ignored, and registration still happens', async () => {
    k = await start(
      manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })], { default: 'de', catalogs: 'locales' }),
      { 'en.json': 'not json', 'de.json': catalog({ 'cmd.greet': 5 as unknown as string }) },
    )
    expect(k.last().map((c) => c.id)).toEqual(['greet'])
    expect(labelOf(k)).toEqual({ $t: 'cmd.greet' })
  })

  it('cleans a catalog label like a manifest label: one line, at most 64 characters', async () => {
    const long = `Label\n\u202e${'long '.repeat(120)}end`
    expect(long.length).toBeGreaterThan(500)
    expect(long.length).toBeLessThan(4000)
    k = await start(manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })]), { 'en.json': catalog({ 'cmd.greet': long }) })
    const label = labelOf(k)
    expect(typeof label).toBe('string')
    expect([...(label as string)].length).toBeLessThanOrEqual(64)
    expect(label).not.toMatch(/[\n\u202e]/)
    expect(label as string).toMatch(/^Label/)
  })

  it('leaves the $t object for a catalog label that is empty once cleaned, so the registry falls back to the name', async () => {
    k = await start(manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })]), { 'en.json': catalog({ 'cmd.greet': ' \n\u202e ' }) })
    expect(labelOf(k)).toEqual({ $t: 'cmd.greet' })
  })

  it("reads the catalogs again when Hew's language changes while they are being read", async () => {
    let hew = 'en'
    k = await start(manifestOf([cmd('greet')]), { 'en.json': catalog({ a: 'A' }), 'de.json': catalog({ a: 'Ä' }) }, {
      locale: () => hew,
      onRead: (path) => {
        if (path === 'locales/en.json') hew = 'de'
      },
    })
    expect(k.reads).toContain('locales/de.json')
    expect(k.published.at(-1)?.langs.get(ID)?.chain).toEqual(['de', 'en'])
  })

  it("reads again for a language change that lands during the second read too", async () => {
    let hew = 'en'
    k = await start(manifestOf([cmd('greet')]), { 'en.json': catalog({ a: 'A' }), 'de.json': catalog({ a: 'Ä' }), 'fr.json': catalog({ a: 'À' }) }, {
      locale: () => hew,
      onRead: (path) => {
        if (path === 'locales/en.json' && hew === 'en') hew = 'de'
        else if (path === 'locales/de.json') hew = 'fr'
      },
    })
    expect(k.published.at(-1)?.langs.get(ID)?.chain).toEqual(['fr', 'en'])
  })

  it('registers once, with the catalogs already read, even though registration is synchronous', async () => {
    k = await start(manifestOf([cmd('greet', { label: { $t: 'cmd.greet' } })], { default: 'de', catalogs: 'locales' }), { 'en.json': catalog({ 'cmd.greet': 'Say hello' }), 'de.json': catalog({ 'cmd.greet': 'Hallo sagen' }) }, { hew: 'de' })
    const forPlugin = k.registered.filter((r) => r.id === ID)
    expect(forPlugin.length).toBeGreaterThanOrEqual(1)
    // Every list handed over carries the resolved string, never an
    // unresolved one that a later call fixes.
    for (const r of forPlugin) expect(r.commands[0].label).toBe('Say hello')
  })
})
