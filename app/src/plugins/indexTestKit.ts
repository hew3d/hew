/* oxlint-disable lingui/no-unlocalized-strings -- plugin install copy and identifiers; English only until the feature graduates. */
/**
 * Shared pieces for the plugin list tests: a plugin list and its packages, a
 * fetcher that serves them, stand-ins for the two list exports of the kernel
 * and for the source address ones, and Web Locks that queue by name.
 */

import { FakeDir } from '../test/opfsFake'
import { RemoteFetchError, type RemoteFetcher } from '../library/remoteFetcher'
import { storedZipOf as storedZip } from './storedZip'
import { fakeWasm, manifestJson, type ManifestInput } from './testKit'
import type { LockProvider, PluginWasm } from './webPluginStore'

export const LIST_URL = 'https://list.example/plugin-list.json'
export const GIT = 'github:acme/tools'
export const WEB = 'web:pages.example/tools'
export const COMMIT = 'c'.repeat(40)
export const HOUR = 60 * 60 * 1000

/** SHA-256 as lowercase hex, without waiting (this file is type-checked as
 *  app code, which has no `node:crypto`). */
export function sha256(bytes: Uint8Array): string {
  const primes: number[] = []
  for (let n = 2; primes.length < 64; n++) if (primes.every((p) => n % p !== 0)) primes.push(n)
  const frac = (x: number): number => ((x % 1) * 2 ** 32) >>> 0
  const k = primes.map((p) => frac(Math.cbrt(p)))
  const h = primes.slice(0, 8).map((p) => frac(Math.sqrt(p)))
  const data = new Uint8Array(((bytes.length + 72) >> 6) << 6)
  data.set(bytes)
  data[bytes.length] = 0x80
  const view = new DataView(data.buffer)
  view.setUint32(data.length - 4, bytes.length * 8)
  const ror = (x: number, n: number): number => (x >>> n) | (x << (32 - n))
  const w = new Uint32Array(64)
  for (let at = 0; at < data.length; at += 64) {
    for (let i = 0; i < 64; i++) {
      w[i] =
        i < 16
          ? view.getUint32(at + i * 4)
          : w[i - 16] + w[i - 7] + (ror(w[i - 15], 7) ^ ror(w[i - 15], 18) ^ (w[i - 15] >>> 3)) + (ror(w[i - 2], 17) ^ ror(w[i - 2], 19) ^ (w[i - 2] >>> 10))
    }
    let [a, b, c, d, e, f, g, j] = h
    for (let i = 0; i < 64; i++) {
      const t1 = (j + (ror(e, 6) ^ ror(e, 11) ^ ror(e, 25)) + ((e & f) ^ (~e & g)) + k[i] + w[i]) >>> 0
      const t2 = ((ror(a, 2) ^ ror(a, 13) ^ ror(a, 22)) + ((a & b) ^ (a & c) ^ (b & c))) >>> 0
      ;[a, b, c, d, e, f, g, j] = [(t1 + t2) >>> 0, a, b, c, (d + t1) >>> 0, e, f, g]
    }
    ;[a, b, c, d, e, f, g, j].forEach((v, i) => (h[i] = (h[i] + v) >>> 0))
  }
  return h.map((v) => v.toString(16).padStart(8, '0')).join('')
}

/** The bytes of a `.hewplugin`. */
export function packageBytes(over: ManifestInput = {}): Uint8Array {
  return new Uint8Array(
    storedZip({ 'hew-plugin.json': manifestJson(over), 'dist/': '', 'dist/background.js': '// background' }),
  )
}

/** A version of a list entry, matching `bytes`. */
export function listed(version: string, bytes: Uint8Array, over: Record<string, unknown> = {}) {
  return {
    version,
    commit: COMMIT,
    package: `dist/p-${version}.hewplugin`,
    sha256: sha256(bytes),
    bytes: bytes.length,
    api: 1,
    status: 'ok',
    requires: [],
    ...over,
  }
}

export function entry(id: string, versions: Record<string, unknown>[], over: Record<string, unknown> = {}) {
  return { id, source: GIT, listed: true, name: id, versions, ...over }
}

export function listJson(plugins: unknown[], blocked: unknown[] = []): string {
  return JSON.stringify({ hew: 1, built: '2026-01-01T00:00:00Z', plugins, blocked })
}

/** The address `fakeSourceUrls` builds for one file. */
export const fileUrl = (source: string, path: string, commit?: string): string =>
  `https://files.example/${source}/${commit ?? 'head'}/${path}`

/** `library/sourcesWasm`'s two address functions, in the small. */
export const fakeSources = {
  parseSourceRef: (text: string) => [{ kind: text.split(':')[0], canonical: text }],
  sourceUrls: (ref: { canonical: string }, paths: string[], commit?: string) => ({
    resolve: null,
    index: fileUrl(ref.canonical, 'hew.json', commit),
    files: paths.map((p) => fileUrl(ref.canonical, p, commit)),
  }),
  SourceWasmError: class extends Error {},
}

export interface FakeFetcher extends RemoteFetcher {
  /** What each request answers with; an address not here is a 404. */
  served: Map<string, Uint8Array | RemoteFetchError>
  calls: [url: string, maxBytes: number][]
  on: boolean
}

export function fakeFetcher(): FakeFetcher {
  const f: FakeFetcher = {
    served: new Map(),
    calls: [],
    on: true,
    available: () => f.on,
    async fetchBytes(url, maxBytes) {
      f.calls.push([url, maxBytes])
      const answer = f.served.get(url) ?? new RemoteFetchError('http_status', 404)
      if (answer instanceof RemoteFetchError) throw answer
      if (answer.length > maxBytes) throw new RemoteFetchError('too_large')
      return new Uint8Array(answer)
    },
  }
  return f
}

interface FakeList {
  plugins: ReturnType<typeof entry>[]
  blocked: { id: string; version?: string; reason: string; link?: string }[]
}

interface FakeState {
  id: string
  version?: string
  source?: string
  unreadable?: boolean
}

function parsed(text: string): FakeList {
  let value: unknown
  try {
    value = JSON.parse(text)
  } catch {
    value = null
  }
  const v = value as ({ hew?: unknown } & FakeList) | null
  if (v === null || v.hew !== 1 || !Array.isArray(v.plugins)) throw 'plugin_list_invalid: Hew could not read the plugin list.'
  return v
}

const newer = (a: string, b: string): boolean => a.localeCompare(b, undefined, { numeric: true }) > 0

function highest(p: ReturnType<typeof entry>): Record<string, unknown> | undefined {
  return [...p.versions]
    .filter((v) => v.status === 'ok')
    .sort((a, b) => (newer(String(a.version), String(b.version)) ? -1 : 1))[0]
}

function offerFor(list: FakeList, have: FakeState) {
  const none = { needsPlugins: [] }
  if (have.source === 'dir') return { kind: 'folder', ...none }
  if (have.unreadable === true) return { kind: 'unreadable', ...none }
  const block = list.blocked.find((b) => b.id === have.id && (b.version === undefined || b.version === have.version))
  if (block !== undefined) return { kind: 'blocked', reason: block.reason, ...(block.link ? { link: block.link } : {}), ...none }
  const p = list.plugins.find((x) => x.id === have.id)
  if (p === undefined || !p.listed) return { kind: 'unlisted', ...none }
  const best = highest(p)
  return best !== undefined && newer(String(best.version), have.version ?? '0')
    ? { kind: 'update', version: String(best.version), ...none }
    : { kind: 'current', ...none }
}

/** `testKit`'s kernel with the two list exports: enough of the offer rules
 *  for the store and the list module; the real ones are `plugin-host`'s. */
export function fakeIndexWasm(): Required<Pick<PluginWasm, 'plugin_list_view' | 'plugin_list_stage'>> & PluginWasm {
  return {
    ...fakeWasm(),
    plugin_list_view(text, installedJson) {
      if (text === undefined || text === '') {
        return JSON.stringify({ stale: false, state: 'none', plugins: [], installed: [], updates: 0 })
      }
      const list = parsed(text)
      const have = JSON.parse(installedJson) as FakeState[]
      const installed = have.filter((h) => h.source !== 'dir').map((h) => ({ id: h.id, offer: offerFor(list, h), previousBlocked: false }))
      const plugins = list.plugins.map((p) => {
        const h = have.find((x) => x.id === p.id)
        const best = highest(p)
        const icon = (p as { icon?: { sha256: string } }).icon
        return {
          id: p.id,
          name: p.name,
          description: '',
          author: { name: 'Acme' },
          license: 'MIT',
          shop: false,
          ...(icon ? { iconSha256: icon.sha256 } : {}),
          version: String(best?.version),
          requires: [],
          offer: h === undefined ? { kind: 'install', version: String(best?.version), needsPlugins: [] } : offerFor(list, h),
          permissions: [],
          optional: [],
          warnings: [],
        }
      })
      return JSON.stringify({
        stale: false,
        state: 'ready',
        plugins,
        installed,
        updates: installed.filter((i) => i.offer.kind === 'update' || i.offer.kind === 'replace').length,
      })
    },
    plugin_list_stage(text, _installedJson, _running, id) {
      const list = parsed(text)
      const block = list.blocked.find((b) => b.id === id && b.version === undefined)
      if (block !== undefined) throw `install_blocked: The Hew plugin list blocked this plugin: ${block.reason}`
      const p = list.plugins.find((x) => x.id === id && x.listed)
      const best = p === undefined ? undefined : highest(p)
      if (p === undefined || best === undefined) throw 'install_not_on_list: This version is no longer available.'
      const { version, commit, package: path, sha256, bytes } = best
      return JSON.stringify({ id, version, source: p.source, commit, package: path, sha256, bytes })
    },
  }
}

/** Web Locks that queue by name, so a lock may be taken while another name
 *  is held, as the browser allows. */
export function namedLocks(): LockProvider & { log: string[] } {
  const tails = new Map<string, Promise<unknown>>()
  const locks = {
    log: [] as string[],
    request<T>(name: string, callback: () => Promise<T>): Promise<T> {
      const run = (tails.get(name) ?? Promise.resolve()).then(async () => {
        locks.log.push(name)
        return callback()
      })
      tails.set(
        name,
        run.catch(() => undefined),
      )
      return run
    },
  }
  return locks
}

/** Writes a file into the fake file system by slash path. */
export async function putAt(root: FakeDir, path: string, content: string | Uint8Array): Promise<void> {
  const parts = path.split('/')
  let dir = root
  for (const p of parts.slice(0, -1)) dir = await dir.getDirectoryHandle(p, { create: true })
  const bytes = typeof content === 'string' ? new TextEncoder().encode(content) : content
  dir.files.set(parts[parts.length - 1], { bytes: new Uint8Array(bytes), mtime: 1 })
}

export const LIST_PATH = 'plugins/.index/plugin-list.json'
export const STATE_PATH = 'plugins/.index/state.json'

/** Puts a cached list in place, fetched at `fetchedAt`. */
export async function cacheList(root: FakeDir, text: string, fetchedAt: number): Promise<void> {
  await putAt(root, LIST_PATH, text)
  await putAt(root, STATE_PATH, JSON.stringify({ fetchedAt }))
}
