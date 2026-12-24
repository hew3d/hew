/**
 * The web build's side of the plugin list: its address, the cache in
 * `plugins/.index/` (`plugin-list.json`, `state.json` holding `fetchedAt` in
 * milliseconds, `icons/<sha256>.png`), the view, the blocks a list brings and
 * the start check. The rules for what is offered run in the kernel
 * (`plugin_list_view`, `plugin_list_stage`); staging is the web store's
 * (`stageIndex`), which reads the cache through this module.
 *
 * The kernel has no call that answers "is this blocked", so the cached
 * list's `blocked` entries are read here, as `parse_list` in `plugin-host`
 * reads them. Only a list the kernel accepted is ever cached.
 */

import { i18n } from '@lingui/core'
import { msg } from '@lingui/core/macro'
import { appVersionString } from '../buildInfo'
import { sha256Hex } from '../library/itemFiles'
import { RemoteFetchError, webFetcher, type RemoteFetcher } from '../library/remoteFetcher'
import { parseSourceRef, sourceUrls } from '../library/sourcesWasm'
import { readFileIn, subdir, writeFileIn } from '../io/opfs'
import { PluginError, toPluginError } from './pluginError'
import { blockedLine, cleanText, MAX_BLOCK_REASON_CHARS } from './pluginText'
import { blockOf, isDeveloperFolder, type Blocked, type IndexView, type Listed } from './types'
import type { LockProvider, WebPluginDeps, WebPluginStore } from './webPluginStore'

/** The list's address. */
export const DEFAULT_PLUGIN_LIST_URL = 'https://raw.githubusercontent.com/hew3d/catalog/data/plugin-list.json'

/** The address for this build: `VITE_HEW_PLUGIN_LIST_URL` replaces it, and
 *  an empty value turns the list off. */
export function pluginListUrlFor(env: { VITE_HEW_PLUGIN_LIST_URL?: string | undefined }): string {
  const over = env.VITE_HEW_PLUGIN_LIST_URL
  return over === undefined ? DEFAULT_PLUGIN_LIST_URL : over.trim()
}

/** The largest list that is read (`MAX_LIST_BYTES`). */
const MAX_LIST_BYTES = 4 * 1024 * 1024
/** The largest icon (`MAX_ICON_BYTES`). */
const MAX_ICON_BYTES = 256 * 1024
const MAX_LINK_BYTES = 2048
/** The start check asks again when the cached list is older than this. */
const START_CHECK_AGE_MS = 6 * 60 * 60 * 1000
const INDEX_LOCK = 'hew-plugins-index'

const PLUGINS_DIR = 'plugins'
/** Not a plugin id, so the store's listing and sweeps pass it by. */
export const CACHE_DIR = '.index'
const LIST_FILE = 'plugin-list.json'
const STATE_FILE = 'state.json'
const ICONS_DIR = 'icons'

// ---- what the store and this module share --------------------------------

/** Where the list comes from, and whether it is off (I44). */
export function listSource(deps: Pick<WebPluginDeps, 'fetcher' | 'listUrl'>): {
  fetcher: RemoteFetcher
  url: string
  off: () => boolean
} {
  const fetcher = deps.fetcher ?? webFetcher()
  const url =
    deps.listUrl ?? pluginListUrlFor({ VITE_HEW_PLUGIN_LIST_URL: import.meta.env.VITE_HEW_PLUGIN_LIST_URL as string | undefined })
  return { fetcher, url, off: () => url === '' || !fetcher.available() }
}

type JsonObject = Record<string, unknown>

const isObject = (v: unknown): v is JsonObject => typeof v === 'object' && v !== null && !Array.isArray(v)

export interface CachedList {
  /** The list as fetched. */
  text: string
  plugins: unknown[]
  blocked: unknown[]
  fetchedAt?: number
}

const strictText = (bytes: Uint8Array): string => new TextDecoder('utf-8', { fatal: true }).decode(bytes)

/** The cached list, or null when there is none that reads as one. */
export async function readCachedList(root: FileSystemDirectoryHandle): Promise<CachedList | null> {
  const plugins = await subdir(root, PLUGINS_DIR, false)
  const cache = plugins === null ? null : await subdir(plugins, CACHE_DIR, false)
  if (cache === null) return null
  let text: string
  let list: unknown
  try {
    text = strictText(await readFileIn(cache, LIST_FILE))
    list = JSON.parse(text)
  } catch {
    return null
  }
  if (!isObject(list) || list.hew !== 1 || !Array.isArray(list.plugins)) return null
  const blocked = list.blocked === undefined ? [] : list.blocked
  if (!Array.isArray(blocked)) return null
  let fetchedAt: number | undefined
  try {
    const state: unknown = JSON.parse(strictText(await readFileIn(cache, STATE_FILE)))
    if (isObject(state) && typeof state.fetchedAt === 'number') fetchedAt = state.fetchedAt
  } catch {
    /* a list with no readable state is as old as can be */
  }
  return { text, plugins: list.plugins, blocked, ...(fetchedAt === undefined ? {} : { fetchedAt }) }
}

const SEMVER =
  /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)(-(0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*)(\.(0|[1-9]\d*|\d*[a-zA-Z-][0-9a-zA-Z-]*))*)?(\+[0-9a-zA-Z-]+(\.[0-9a-zA-Z-]+)*)?$/

/** A link Hew shows: https, and nothing in it that hides. */
function httpsLink(link: string): string | undefined {
  const plain =
    new TextEncoder().encode(link).length <= MAX_LINK_BYTES &&
    !link.includes(' ') &&
    cleanText(link, Number.MAX_SAFE_INTEGER) === link
  return plain && link.startsWith('https://') ? link : undefined
}

/** The block the list puts on `id` at `version`, as the record keeps it: a
 *  block of the whole id first, then one naming the version. An entry with a
 *  usable id and anything else wrong blocks the whole id (`parse_blocked`). */
export function blockFor(list: CachedList, id: string, version?: string): Blocked | null {
  let named: Blocked | null = null
  for (const entry of list.blocked) {
    if (!isObject(entry) || entry.id !== id) continue
    const { version: v = null, reason, link = null } = entry
    const wrong =
      (v !== null && !(typeof v === 'string' && SEMVER.test(v))) ||
      typeof reason !== 'string' ||
      (link !== null && typeof link !== 'string')
    const kept = typeof link === 'string' ? httpsLink(link) : undefined
    const block: Blocked = {
      reason: cleanText(typeof reason === 'string' ? reason : '', MAX_BLOCK_REASON_CHARS),
      ...(kept === undefined ? {} : { link: kept }),
    }
    if (wrong || v === null) return block
    if (v === version) named ??= { ...block, version }
  }
  return named
}

/** What the person reads when a block stands in the way. */
export function blockedError(reason: string): PluginError {
  return new PluginError('install_blocked', blockedLine(reason), { reason: cleanText(reason, MAX_BLOCK_REASON_CHARS) })
}

/** The installed records as the kernel's list calls take them
 *  (`InstalledState`). */
export function installedStates(rows: readonly Listed[]): unknown[] {
  return rows.map((row) => {
    if (row.kind !== 'installed') return { id: row.id, unreadable: true }
    const { source } = row.installed
    // Either direction: `previousBlocked` is asked of the kept copy.
    const kept = row.previous_version ?? row.kept_newer_version ?? null
    return {
      id: row.installed.id,
      version: row.installed.version,
      source: isDeveloperFolder(source) ? 'dir' : source.kind === 'index' ? 'index' : 'file',
      blocked: blockOf(row.installed) !== null,
      ...(kept === null ? {} : { previousVersion: kept }),
    }
  })
}

/** The address of one file of a listed source, pinned to `commit`. The
 *  kernel must be loaded. */
export function listedFileUrl(source: string, path: string, commit: string | undefined): string {
  const [ref] = parseSourceRef(source)
  return sourceUrls(ref, [path], commit).files[0]
}

/** A fetch failure under its Library code, in the desktop shell's words. */
export function fetchRefusal(e: unknown): PluginError {
  if (!(e instanceof RemoteFetchError)) return toPluginError(e)
  const { status } = e
  const text: Record<RemoteFetchError['code'], string> = {
    offline: i18n._(msg`You are offline.`),
    network: i18n._(msg`Hew could not reach the server.`),
    timeout: i18n._(msg`The server took too long to answer.`),
    rate_limited: i18n._(msg`The server is limiting requests. Try again later.`),
    http_status:
      status === undefined
        ? i18n._(msg`The server answered with an error.`)
        : i18n._(msg`The server answered ${status}.`),
    too_many_redirects: i18n._(msg`The server redirected too many times.`),
    not_https: i18n._(msg`The address is not https.`),
    too_large: i18n._(msg`The download is too large.`),
  }
  return new PluginError(e.code, text[e.code], status === undefined ? {} : { status })
}

// ---- the view, the blocks and the start check ----------------------------

export interface PluginIndexDeps extends WebPluginDeps {
  /** The store whose records the view describes and the blocks are written
   *  to. */
  store: Pick<WebPluginStore, 'list' | 'previous' | 'setBlocked' | 'announce'>
}

export interface StartCheck {
  /** Settles when the background request, if one was due, and the blocks it
   *  brought are done. Never rejects. */
  settled: Promise<void>
}

export interface PluginIndex {
  /** The view of the cached list; no request. */
  view(): Promise<IndexView>
  /** Fetches, caches, applies blocks and answers the view. */
  refresh(): Promise<IndexView>
  /** A listed plugin's icon bytes, from the cache or, when `mayFetch`,
   *  fetched and checked; null when there is none to be had. */
  icon(id: string, mayFetch: boolean): Promise<Uint8Array | null>
  /** Resolves once the cached list's blocks are applied. `allowed` is the
   *  check-sources setting. Runs once; a later call gets the same answer. */
  startCheck(allowed: boolean): Promise<StartCheck>
}

const emptyView = (state: IndexView['state'], stale: boolean): IndexView => ({
  stale,
  state,
  plugins: [],
  installed: [],
  updates: 0,
})

export function makePluginIndex(deps: PluginIndexDeps): PluginIndex {
  const opfsRoot = deps.opfsRoot ?? (() => navigator.storage.getDirectory())
  const now = deps.now ?? (() => Date.now())
  const hewVersion = deps.hewVersion ?? appVersionString
  const { fetcher, url, off } = listSource(deps)
  /** The list could not be reached at the last fetch. */
  let stale = false
  let started: Promise<StartCheck> | null = null

  /** One fetch and write of the cache at a time, across tabs. The store's
   *  lock is taken inside it, never the other way round. */
  const locked = <T>(fn: () => Promise<T>): Promise<T> => {
    const locks =
      deps.locks !== undefined
        ? deps.locks
        : typeof navigator !== 'undefined' && navigator.locks
          ? (navigator.locks as unknown as LockProvider)
          : null
    return locks === null ? fn() : locks.request(INDEX_LOCK, fn)
  }

  const cached = async (): Promise<CachedList | null> => readCachedList(await opfsRoot())

  /** `plugin_list_view` on `text`; a list that does not parse is refused. */
  const kernelView = async (text: string, installed: unknown[]): Promise<IndexView> => {
    const wasm = await deps.wasm()
    if (wasm.plugin_list_view === undefined) {
      throw new PluginError('unsupported', i18n._(msg`This build of Hew cannot read the plugin list.`), { what: 'list' })
    }
    try {
      return JSON.parse(wasm.plugin_list_view(text, JSON.stringify(installed), hewVersion())) as IndexView
    } catch (e) {
      throw toPluginError(e)
    }
  }

  async function view(): Promise<IndexView> {
    if (off()) return emptyView('off', false)
    const list = await cached()
    if (list === null) return emptyView('none', false)
    const answer = await kernelView(list.text, installedStates(await deps.store.list()))
    return { ...answer, stale, ...(list.fetchedAt === undefined ? {} : { fetchedAt: list.fetchedAt }) }
  }

  /** Writes the cached list's blocks to the records, and clears the ones it
   *  no longer holds. With nothing cached, every record is left alone. */
  async function applyBlocks(): Promise<void> {
    for (let list = await cached(); list !== null; ) {
      for (const row of await deps.store.list()) {
        let id: string
        let block: Blocked | null
        if (row.kind === 'installed') {
          const { installed } = row
          id = installed.id
          // A developer folder takes no block, and loses one it carries.
          block = isDeveloperFolder(installed.source) ? null : blockFor(list, id, installed.version)
          if (block === null && blockOf(installed) === null) continue
        } else {
          // Its version is unknown, so only a block of the whole id is
          // written, and one is cleared only when the list names the id
          // nowhere.
          id = row.id
          block = blockFor(list, id)
          if (block === null && list.blocked.some((b) => isObject(b) && b.id === id)) continue
        }
        try {
          await deps.store.setBlocked(id, block)
        } catch {
          /* gone or unreadable since the listing; the next apply tries again */
        }
      }
      // Another tab may have cached a newer list meanwhile; its blocks are
      // the ones to leave in place.
      const after = await cached()
      if (after === null || after.text === list.text) return
      list = after
    }
  }

  /** Fetches the list and caches it. A failure leaves the cache; a list
   *  that could not be reached also marks it stale. */
  async function fetchList(): Promise<void> {
    const invalid = (): PluginError => new PluginError('plugin_list_invalid', i18n._(msg`Hew could not read the plugin list.`))
    let bytes: Uint8Array
    try {
      bytes = await fetcher.fetchBytes(url, MAX_LIST_BYTES)
    } catch (e) {
      // An oversized list was reached; it is the list that is wrong.
      if (e instanceof RemoteFetchError && e.code === 'too_large') throw invalid()
      stale = true
      throw fetchRefusal(e)
    }
    let text: string
    try {
      text = strictText(bytes)
    } catch {
      throw invalid()
    }
    await kernelView(text, [])
    const root = await opfsRoot()
    const plugins = await root.getDirectoryHandle(PLUGINS_DIR, { create: true })
    const cache = await plugins.getDirectoryHandle(CACHE_DIR, { create: true })
    await writeFileIn(cache, LIST_FILE, bytes)
    await writeFileIn(cache, STATE_FILE, new TextEncoder().encode(JSON.stringify({ fetchedAt: now() })))
    stale = false
  }

  async function backgroundCheck(allowed: boolean): Promise<void> {
    if (!allowed || off()) return
    const rows = await deps.store.list()
    if (!rows.some((r) => r.kind === 'installed' && r.installed.source.kind === 'index')) return
    await locked(async () => {
      // Read again under the lock: another tab may just have fetched.
      const at = (await cached())?.fetchedAt
      if (at !== undefined && now() >= at && now() - at <= START_CHECK_AGE_MS) return
      await fetchList()
      await applyBlocks()
      deps.store.announce()
    })
  }

  return {
    view,

    async refresh() {
      if (off()) return emptyView('off', false)
      await locked(async () => {
        await fetchList()
        await applyBlocks()
        deps.store.announce()
      })
      return view()
    },

    async icon(id, mayFetch) {
      if (off()) return null
      try {
        const list = await cached()
        const plugin = list?.plugins.find((p): p is JsonObject => isObject(p) && p.id === id)
        if (plugin === undefined || typeof plugin.source !== 'string' || !isObject(plugin.icon)) return null
        const { path, commit, sha256, bytes } = plugin.icon
        // The hash names the cached file, so it is checked before use.
        if (typeof sha256 !== 'string' || !/^[0-9a-f]{64}$/.test(sha256)) return null
        if (typeof path !== 'string' || typeof bytes !== 'number' || bytes > MAX_ICON_BYTES) return null
        const root = await opfsRoot()
        const plugins = await root.getDirectoryHandle(PLUGINS_DIR)
        const cache = await plugins.getDirectoryHandle(CACHE_DIR)
        const icons = await subdir(cache, ICONS_DIR, false)
        const name = `${sha256}.png`
        if (icons !== null) {
          try {
            const have = await readFileIn(icons, name)
            if ((await sha256Hex(have)) === sha256) return have
          } catch {
            /* not cached yet */
          }
        }
        if (!mayFetch) return null
        // The address builder is the kernel's.
        await deps.wasm()
        const from = listedFileUrl(plugin.source, path, typeof commit === 'string' ? commit : undefined)
        const got = await fetcher.fetchBytes(from, bytes)
        if (got.length !== bytes || (await sha256Hex(got)) !== sha256) return null
        await writeFileIn(await cache.getDirectoryHandle(ICONS_DIR, { create: true }), name, got)
        return got
      } catch {
        return null
      }
    },

    startCheck(allowed) {
      started ??= (async () => {
        // Neither step may keep the plugin host from starting.
        await applyBlocks().catch(() => undefined)
        return { settled: backgroundCheck(allowed).catch(() => undefined) }
      })()
      return started
    },
  }
}
