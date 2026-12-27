/**
 * WebLibraryStore — browser implementation of LibraryStore.
 *
 * One storage engine, two roots. Everything is written against
 * `FileSystemDirectoryHandle`, which both roots speak:
 *
 * - **Browser storage** (default): an origin-private file system directory
 *   (`navigator.storage.getDirectory()` → `library/`). No permission
 *   prompts, works in every evergreen browser, but private to this browser
 *   profile on this device — and cleared with site data, which is why the
 *   first successful write requests `navigator.storage.persist()` and the
 *   detail pane offers Download (capabilities().canDownload).
 *
 * - **A bound folder** (Chromium): a real directory the user picked via
 *   `showDirectoryPicker()`, persisted as a handle in IndexedDB. The
 *   library becomes ordinary `.hew` files on disk — the same folder the
 *   desktop app can use, or a cloud-synced folder (Dropbox/Drive/OneDrive),
 *   which is bring-your-own-cloud with zero cloud code. Permission does not
 *   always survive a browser restart: `list()` re-requests it while user
 *   activation is live, and otherwise reports `needsReconnect` through
 *   `webStorage()` so the Library dialog can show a real Reconnect button
 *   (whose click IS the user gesture `requestPermission` needs).
 *
 * Folder layout mirrors the desktop store exactly (tauriLibraryStore.ts):
 * `.hew` files at the root or one `Components/` / `Materials/` / `Models/`
 * subfolder down, plus a flat `.thumbnails/` cache keyed by content hash.
 * The same names are valid on both platforms, so a bound folder is
 * interchangeable with a desktop library folder.
 *
 * Config (mode + folder handle) lives in IndexedDB db `hew-library`,
 * store `config` — handles are structured-cloneable, which is the only
 * way to persist one. All IndexedDB access is guarded the way
 * `recents.ts` guards it: an environment without working IndexedDB
 * degrades to browser-storage mode with nothing persisted.
 *
 * Cross-tab change notification rides a BroadcastChannel — the browser
 * counterpart of the desktop shell's app-wide 'library-changed' event.
 * BroadcastChannel does NOT deliver to the posting context, so mutations
 * notify local listeners directly as well.
 */

import { t } from '@lingui/core/macro'
import type { LibraryFileEntry } from '../library/types'
import type { LibraryStore, NotCopied } from './libraryStore'
import { originRoot, readFileIn, subdir, writeFileIn } from './opfs'

/* oxlint-disable lingui/no-unlocalized-strings -- on-disk folder names and storage keys, identifiers */
/** The category subfolders, identical to the desktop store's. */
const CATEGORY_DIRS = ['Components', 'Materials', 'Models', 'Profiles'] as const

const THUMB_DIR = '.thumbnails'

/** The sources list beside the items, and its cache directory (design
 * 6.5). Neither is an item; both are dot-names. */
const SOURCES_FILE = '.sources.json'
const SOURCES_CACHE_DIR = '.sources'

/** Web Lock name prefix held by a window editing a Library item. */
const EDIT_LOCK_PREFIX = 'hew-library-edit:'
/* oxlint-disable-next-line lingui/no-unlocalized-strings -- Web Lock name, an identifier */
const SOURCES_LOCK = 'hew-library-sources'

/** BroadcastChannel message for a sources-file change. Any other message
 * is the item/root notice. */
const SOURCES_NOTICE = 'library-sources-changed'

/** OPFS directory holding the browser-storage library. */
const OPFS_LIBRARY_DIR = 'library'

const DB_NAME = 'hew-library'
const CONFIG_STORE = 'config'
const KEY_MODE = 'mode'
const KEY_FOLDER_HANDLE = 'folderHandle'
const KEY_NOT_COPIED = 'notCopied'
/* oxlint-enable lingui/no-unlocalized-strings */

const BROADCAST_CHANNEL = 'hew-library'

type Mode = 'browser' | 'folder'

/** The stored form of {@link NotCopied}: `from` is the old folder's handle,
 * null for browser storage. */
interface NotCopiedRecord {
  from: FileSystemDirectoryHandle | null
  names: string[] | null
  /** What earlier changes left in other folders. */
  earlier?: NotCopiedRecord[]
}

/** True when this browser can host a library at all. Sync on purpose — the
 * facade's `available()` is sync. */
export function webLibrarySupported(): boolean {
  return (
    typeof navigator !== 'undefined' &&
    typeof navigator.storage !== 'undefined' &&
    typeof navigator.storage.getDirectory === 'function'
  )
}

/**
 * Validate a relative item name, mirroring the desktop's rule
 * (`valid_item_name` in crates/library): at most one subfolder segment, and only
 * one of the three category names in that position; every segment
 * non-empty with no leading `.` (so no `..` segment), no backslashes and no
 * drive prefix. Throws on violation — same posture
 * as the shell, which rejects rather than sanitizes.
 */
function validateItemName(name: string): { dir: string | null; base: string } {
  if (name.includes('\\') || name.split('/').some((s) => /^[a-z]:/i.test(s))) {
    throw new Error(`invalid library item name: ${name}`)
  }
  const segments = name.split('/')
  if (segments.some((s) => s === '' || s.startsWith('.'))) {
    throw new Error(`invalid library item name: ${name}`)
  }
  if (!segments[segments.length - 1].toLowerCase().endsWith('.hew')) {
    throw new Error(`invalid library item name: ${name}`)
  }
  if (segments.length === 1) return { dir: null, base: segments[0] }
  if (segments.length === 2 && (CATEGORY_DIRS as readonly string[]).includes(segments[0])) {
    return { dir: segments[0], base: segments[1] }
  }
  throw new Error(`invalid library item name: ${name}`)
}

/** Source-cache keys: 1-96 chars of lowercase letters, digits, `-` and `_`,
 * never starting with `-` or `_` (the Rust `valid_source_cache_key`). */
function validateSourceCacheKey(key: string): void {
  if (!/^[a-z0-9][a-z0-9_-]{0,95}$/.test(key)) {
    throw new Error(`invalid source cache key: ${key}`)
  }
}

/** The pure merge rule (the Rust `merge_source_entry`): change only the
 * entry whose `source` equals `source`; replace in place, append, or remove
 * on null. Throws on a corrupt file, a non-array `sources`, or an entry
 * naming a different source. Never repairs silently. */
function mergeSourceEntry(
  current: Uint8Array | null,
  source: string,
  entry: Record<string, unknown> | null,
): Uint8Array {
  let doc: Record<string, unknown>
  if (current === null || current.length === 0) {
    doc = { hew: 1, sources: [] }
  } else {
    let parsed: unknown
    try {
      parsed = JSON.parse(new TextDecoder().decode(current))
    } catch {
      throw new Error('the sources file is not valid JSON')
    }
    if (parsed === null || typeof parsed !== 'object' || Array.isArray(parsed)) {
      throw new Error('the sources file is not a JSON object')
    }
    doc = parsed as Record<string, unknown>
  }
  if (entry !== null && (typeof entry !== 'object' || entry.source !== source)) {
    throw new Error(`a source entry must name the source ${source}`)
  }
  const list = doc.sources === undefined ? [] : doc.sources
  if (!Array.isArray(list)) throw new Error('the sources file has a non-list "sources"')
  const at = list.findIndex((e) => (e as { source?: unknown } | null)?.source === source)
  if (entry === null) {
    if (at >= 0) list.splice(at, 1)
  } else if (at >= 0) {
    list[at] = entry
  } else {
    list.push(entry)
  }
  doc.sources = list
  if (doc.hew === undefined) doc.hew = 1
  return new TextEncoder().encode(JSON.stringify(doc, null, 2))
}

/** Thumbnail keys are content hashes — lowercase hex, 8-64 characters, no
 * path characters (the same rule as `valid_thumb_key` in crates/library). */
function validateThumbKey(key: string): void {
  if (!/^[0-9a-f]{8,64}$/.test(key)) {
    throw new Error(`invalid thumbnail key: ${key}`)
  }
}

// ---------------------------------------------------------------------------
// IndexedDB config (mode + persisted folder handle), guarded throughout.
// ---------------------------------------------------------------------------

function safeIndexedDB(): IDBFactory | undefined {
  if (typeof indexedDB === 'undefined') return undefined
  try {
    return indexedDB
  } catch {
    return undefined
  }
}

function openConfigDb(idb: IDBFactory): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = idb.open(DB_NAME, 1)
    req.onupgradeneeded = () => {
      const db = req.result
      if (!db.objectStoreNames.contains(CONFIG_STORE)) {
        db.createObjectStore(CONFIG_STORE)
      }
    }
    req.onsuccess = () => resolve(req.result)
    req.onerror = () => reject(req.error ?? new Error('indexedDB.open failed'))
  })
}

async function configGet<T>(idb: IDBFactory | undefined, key: string): Promise<T | undefined> {
  if (!idb) return undefined
  try {
    const db = await openConfigDb(idb)
    try {
      return await new Promise<T | undefined>((resolve, reject) => {
        const req = db.transaction(CONFIG_STORE, 'readonly').objectStore(CONFIG_STORE).get(key)
        req.onsuccess = () => resolve(req.result as T | undefined)
        req.onerror = () => reject(req.error ?? new Error('get failed'))
      })
    } finally {
      db.close()
    }
  } catch {
    return undefined
  }
}

async function configSet(idb: IDBFactory | undefined, key: string, value: unknown): Promise<void> {
  if (!idb) return
  try {
    const db = await openConfigDb(idb)
    try {
      await new Promise<void>((resolve, reject) => {
        const tx = db.transaction(CONFIG_STORE, 'readwrite')
        tx.objectStore(CONFIG_STORE).put(value, key)
        tx.oncomplete = () => resolve()
        tx.onerror = () => reject(tx.error ?? new Error('put failed'))
      })
    } finally {
      db.close()
    }
  } catch {
    /* best effort — an unpersisted mode just means defaults next launch */
  }
}

// ---------------------------------------------------------------------------
// Directory-handle helpers (shared by both roots).
// ---------------------------------------------------------------------------

/** An entry that is already gone — DOMException NotFoundError, however the
 * environment spells it. */
function isNotFound(err: unknown): boolean {
  return (
    (typeof DOMException !== 'undefined' && err instanceof DOMException && err.name === 'NotFoundError') ||
    (err instanceof Error && err.message.includes('NotFound'))
  )
}

function isValidItemName(name: string): boolean {
  try {
    validateItemName(name)
    return true
  } catch {
    return false
  }
}

/** The subfolder `name`, or null when there is none. A folder that cannot
 * be read throws: it must not look like one with nothing in it. */
async function existingSubdir(
  root: FileSystemDirectoryHandle,
  name: string,
): Promise<FileSystemDirectoryHandle | null> {
  try {
    return await root.getDirectoryHandle(name)
  } catch (err) {
    if (isNotFound(err)) return null
    throw err
  }
}

/** List the `.hew` files directly inside `dir`, names prefixed with
 * `prefix` (`''` or `'Components/'` …). */
async function listHewIn(
  dir: FileSystemDirectoryHandle,
  prefix: string,
): Promise<LibraryFileEntry[]> {
  const out: LibraryFileEntry[] = []
  for await (const [name, handle] of dir.entries()) {
    // A name `read` and `remove` would reject is not listed, as on desktop.
    if (handle.kind !== 'file' || !isValidItemName(prefix + name)) continue
    try {
      const file = await (handle as unknown as FileSystemFileHandle).getFile()
      out.push({ fileName: prefix + name, size: file.size, mtimeMs: file.lastModified })
    } catch {
      /* a file that vanished mid-listing is simply skipped */
    }
  }
  return out
}

// ---------------------------------------------------------------------------
// The store.
// ---------------------------------------------------------------------------

/** Injectable dependencies — production defaults; tests hand in fakes. */
export interface WebLibraryDeps {
  idb?: IDBFactory
  /** OPFS root provider (production: `originRoot`). */
  opfsRoot?: () => Promise<FileSystemDirectoryHandle>
  /** Folder picker (production: `showDirectoryPicker`), or null when the
   * browser has none — capabilities().canChooseFolder follows this. */
  pickDirectory?: (() => Promise<FileSystemDirectoryHandle>) | null
  /** Best-effort durable-storage request (production:
   * `navigator.storage.persist()`). */
  requestPersist?: () => Promise<boolean>
  /** BroadcastChannel factory, or null where unsupported. */
  channel?: BroadcastChannel | null
}

type ResolvedDeps = Omit<Required<WebLibraryDeps>, 'idb'> & { idb: IDBFactory | undefined }

function defaultDeps(): ResolvedDeps {
  return {
    idb: safeIndexedDB(),
    opfsRoot: originRoot,
    pickDirectory:
      typeof showDirectoryPicker === 'function'
        ? () => showDirectoryPicker({ id: 'hew-library', mode: 'readwrite' })
        : null,
    requestPersist: () =>
      typeof navigator.storage.persist === 'function'
        ? navigator.storage.persist()
        : Promise.resolve(false),
    channel:
      typeof BroadcastChannel !== 'undefined' ? new BroadcastChannel(BROADCAST_CHANNEL) : null,
  }
}

export function makeWebLibraryStore(overrides: WebLibraryDeps = {}): LibraryStore {
  const deps = { ...defaultDeps(), ...overrides }

  // --- mode + folder handle (lazily loaded from config, cached) ---------
  let mode: Mode = 'browser'
  let folderHandle: FileSystemDirectoryHandle | null = null
  let needsReconnect = false
  let configLoaded: Promise<void> | null = null

  function loadConfig(): Promise<void> {
    if (!configLoaded) {
      configLoaded = (async () => {
        const [storedMode, storedHandle] = await Promise.all([
          configGet<Mode>(deps.idb, KEY_MODE),
          configGet<FileSystemDirectoryHandle>(deps.idb, KEY_FOLDER_HANDLE),
        ])
        // Derive BOTH ways from what is stored — a reload after another tab
        // switched folder→browser must land on browser, not keep the stale
        // in-memory folder mode.
        if (storedMode === 'folder' && storedHandle) {
          mode = 'folder'
          folderHandle = storedHandle
        } else {
          mode = 'browser'
          folderHandle = storedHandle ?? null
        }
      })()
    }
    return configLoaded
  }

  // --- change notification ----------------------------------------------
  const listeners = new Set<() => void>()
  const notifyLocal = (): void => listeners.forEach((l) => l())
  const sourceListeners = new Set<() => void>()
  const notifySourcesLocal = (): void => sourceListeners.forEach((l) => l())
  // A message from another tab may mean a CONTENT change or a ROOT change
  // (folder bound/unbound there) — drop the memoized config so the next
  // operation re-reads mode + handle from IndexedDB, then re-render. One
  // extra IndexedDB get per external change is the price of two windows
  // never silently writing to different roots.
  // The sources file has its own notice: it never touches the config or the
  // item listeners.
  deps.channel?.addEventListener?.('message', (event?: MessageEvent) => {
    if (event?.data === SOURCES_NOTICE) {
      notifySourcesLocal()
      return
    }
    configLoaded = null
    notCopiedRecord = undefined
    notifyLocal()
  })
  const notifyAll = (): void => {
    notifyLocal()
    try {
      deps.channel?.postMessage('changed')
    } catch {
      /* a closed channel must never break a write */
    }
  }

  const notifySourcesAll = (): void => {
    notifySourcesLocal()
    try {
      deps.channel?.postMessage(SOURCES_NOTICE)
    } catch {
      /* a closed channel must never break a write */
    }
  }
  // Undefined until read from the config.
  let notCopiedRecord: NotCopiedRecord | null | undefined
  // Writes to the sources file run one at a time inside this tab, so two
  // quick writes cannot interleave their re-read and write.
  let sourcesWrites: Promise<unknown> = Promise.resolve()

  // --- durable-storage request: once, after the first successful write ---
  let persistRequested = false
  const requestPersistOnce = (): void => {
    if (persistRequested) return
    persistRequested = true
    void deps.requestPersist().catch(() => {})
  }

  /** Permission on the bound folder. Tries a silent re-grant first (covers
   * Chromium's "allow on every visit"), then an explicit request — which
   * succeeds only while user activation is live (e.g. right after the
   * click that opened the Library). Otherwise flags `needsReconnect` for
   * the dialog's Reconnect button. */
  async function ensureFolderPermission(handle: FileSystemDirectoryHandle): Promise<boolean> {
    const h = handle as unknown as {
      queryPermission?: (d: { mode: string }) => Promise<string>
      requestPermission?: (d: { mode: string }) => Promise<string>
    }
    try {
      const state = (await h.queryPermission?.({ mode: 'readwrite' })) ?? 'granted'
      if (state === 'granted') {
        needsReconnect = false
        return true
      }
      const requested = await h.requestPermission?.({ mode: 'readwrite' })
      if (requested === 'granted') {
        needsReconnect = false
        return true
      }
    } catch {
      /* fall through to needsReconnect */
    }
    needsReconnect = true
    return false
  }

  /** The current root, or null when the bound folder needs a re-grant. */
  async function root(): Promise<FileSystemDirectoryHandle | null> {
    await loadConfig()
    if (mode === 'folder' && folderHandle) {
      if (!(await ensureFolderPermission(folderHandle))) return null
      return folderHandle
    }
    const opfs = await deps.opfsRoot()
    return opfs.getDirectoryHandle(OPFS_LIBRARY_DIR, { create: true })
  }

  /** Root that throws (for mutations, where silence would lose data). */
  async function rootOrThrow(): Promise<FileSystemDirectoryHandle> {
    const r = await root()
    if (r === null) {
      throw new Error(t`The library folder needs permission again — reconnect it in the Library window.`)
    }
    return r
  }

  async function dirFor(
    r: FileSystemDirectoryHandle,
    name: string,
    create: boolean,
  ): Promise<{ dir: FileSystemDirectoryHandle; base: string } | null> {
    const { dir, base } = validateItemName(name)
    if (dir === null) return { dir: r, base }
    const d = await subdir(r, dir, create)
    return d === null ? null : { dir: d, base }
  }

  async function listAll(r: FileSystemDirectoryHandle): Promise<LibraryFileEntry[]> {
    const out = await listHewIn(r, '')
    for (const cat of CATEGORY_DIRS) {
      const d = await existingSubdir(r, cat)
      if (d !== null) out.push(...(await listHewIn(d, `${cat}/`)))
    }
    return out
  }

  /** Copy every item (and cached thumbnail) absent from `target` — the
   * one-way migration run when the user binds a real folder. The source is
   * the CURRENT root (browser storage, or the previously-bound folder), so
   * re-binding carries the library along instead of stranding it in the
   * old folder. Existing files in the target always win; nothing is
   * overwritten. The source copy stays in place either way; what could not
   * be copied is returned (null: the source could not be read at all). */
  async function migrateInto(
    target: FileSystemDirectoryHandle,
    source: FileSystemDirectoryHandle | null,
    only: ReadonlySet<string> | null = null,
  ): Promise<string[] | null> {
    if (source === null) return null
    let entries: LibraryFileEntry[]
    try {
      entries = await listAll(source)
    } catch (err) {
      console.warn('hew library: could not read the old folder', err)
      return null
    }
    const failed: string[] = []
    try {
      for (const entry of entries) {
        if (only !== null && !only.has(entry.fileName)) continue
        try {
          const from = await dirFor(source, entry.fileName, false)
          const to = await dirFor(target, entry.fileName, true)
          if (from === null) continue
          if (to === null) throw new Error('cannot create the folder')
          // Asked file by file: a target that cannot be listed as a whole
          // must not look empty. Only "not there" allows the write.
          const there = await to.dir.getFileHandle(to.base).then(
            () => true,
            (err: unknown) => {
              if (isNotFound(err)) return false
              throw err
            },
          )
          if (there) continue
          await writeFileIn(to.dir, to.base, await readFileIn(from.dir, from.base))
        } catch (err) {
          console.warn(`hew library: could not copy ${entry.fileName} to the new folder`, err)
          failed.push(entry.fileName)
        }
      }
      const srcThumbs = await subdir(source, THUMB_DIR, false)
      if (srcThumbs !== null) {
        const dstThumbs = await subdir(target, THUMB_DIR, true)
        if (dstThumbs !== null) {
          for await (const [name, handle] of srcThumbs.entries()) {
            if (handle.kind !== 'file') continue
            try {
              await dstThumbs.getFileHandle(name)
            } catch {
              try {
                await writeFileIn(
                  dstThumbs,
                  name,
                  await readFileIn(srcThumbs, name),
                )
              } catch {
                /* thumbnails are cache — losing one costs a re-render */
              }
            }
          }
        }
      }
      // The sources list and its cache travel with the items; what the
      // target already has wins.
      try {
        await readFileIn(target, SOURCES_FILE)
      } catch (err) {
        // Only "not there" allows the write: a list that cannot be read
        // may still hold the person's sources.
        if (isNotFound(err)) {
          try {
            await writeFileIn(target, SOURCES_FILE, await readFileIn(source, SOURCES_FILE))
          } catch {
            /* no sources file to carry over */
          }
        }
      }
      const srcCache = await subdir(source, SOURCES_CACHE_DIR, false)
      if (srcCache !== null) {
        const dstCache = await subdir(target, SOURCES_CACHE_DIR, true)
        if (dstCache !== null) {
          for await (const [name, handle] of srcCache.entries()) {
            if (handle.kind !== 'file') continue
            try {
              await dstCache.getFileHandle(name)
            } catch {
              try {
                await writeFileIn(dstCache, name, await readFileIn(srcCache, name))
              } catch {
                /* the cache only buys offline listings */
              }
            }
          }
        }
      }
    } catch (err) {
      // The items are copied by now; what is left is cache.
      console.warn('hew library: could not copy the thumbnails or sources', err)
    }
    return failed
  }

  /** A record and the earlier ones kept under it, newest first. */
  const eachNotCopied = (record: NotCopiedRecord | null): NotCopiedRecord[] =>
    record === null ? [] : [{ from: record.from, names: record.names }, ...(record.earlier ?? [])]

  const packNotCopied = ([first, ...earlier]: NotCopiedRecord[]): NotCopiedRecord | null =>
    first === undefined ? null : earlier.length === 0 ? first : { ...first, earlier }

  async function sameFolder(
    a: FileSystemDirectoryHandle | null,
    b: FileSystemDirectoryHandle | null,
  ): Promise<boolean> {
    if (a === null || b === null || a === b) return a === b
    return (await a.isSameEntry?.(b).catch(() => false)) ?? false
  }

  async function saveNotCopied(record: NotCopiedRecord | null): Promise<void> {
    notCopiedRecord = record
    await configSet(deps.idb, KEY_NOT_COPIED, record)
  }

  async function loadNotCopied(): Promise<NotCopiedRecord | null> {
    if (notCopiedRecord === undefined) {
      notCopiedRecord = (await configGet<NotCopiedRecord | null>(deps.idb, KEY_NOT_COPIED)) ?? null
    }
    return notCopiedRecord
  }

  return {
    available: () => true,

    folderInfo: async () => {
      await loadConfig()
      // A display label, not a filesystem path — the browser has no
      // user-visible absolute path in either mode (LibraryStore.folderInfo).
      if (mode === 'folder' && folderHandle) return { path: folderHandle.name }
      return { path: t`Browser storage` }
    },

    chooseFolder: async () => {
      if (deps.pickDirectory === null) return null
      let picked: FileSystemDirectoryHandle
      try {
        picked = await deps.pickDirectory()
      } catch {
        return null // cancelled
      }
      await loadConfig()
      const from = mode === 'folder' ? folderHandle : null
      const failed = await migrateInto(picked, await root().catch(() => null))
      // Items an earlier change left elsewhere are still not here. This
      // change covers its own source again, and the new folder has its own.
      const earlier: NotCopiedRecord[] = []
      for (const old of eachNotCopied(await loadNotCopied())) {
        if (!(await sameFolder(old.from, from)) && !(await sameFolder(old.from, picked))) earlier.push(old)
      }
      const left = failed === null || failed.length > 0 ? [{ from, names: failed }] : []
      await saveNotCopied(packNotCopied([...left, ...earlier]))
      mode = 'folder'
      folderHandle = picked
      needsReconnect = false
      await configSet(deps.idb, KEY_MODE, 'folder')
      await configSet(deps.idb, KEY_FOLDER_HANDLE, picked)
      notifyAll()
      return picked.name
    },

    notCopied: async (): Promise<NotCopied | null> => {
      const [first, ...earlier] = eachNotCopied(await loadNotCopied()).map((r) => ({
        from: r.from?.name ?? null,
        names: r.names,
      }))
      if (first === undefined) return null
      return earlier.length === 0 ? first : { ...first, earlier }
    },

    retryCopy: async () => {
      // Cached by the time anything shows this, so the permission request
      // below still has the click behind it.
      const records = eachNotCopied(await loadNotCopied())
      if (records.length === 0) return
      const left: NotCopiedRecord[] = []
      for (const record of records) {
        const source =
          record.from === null
            ? await (await deps.opfsRoot()).getDirectoryHandle(OPFS_LIBRARY_DIR, { create: true })
            : (await ensureFolderPermission(record.from))
              ? record.from
              : null
        const target = await rootOrThrow()
        const failed = await migrateInto(target, source, record.names === null ? null : new Set(record.names))
        if (failed === null || failed.length > 0) left.push({ from: record.from, names: failed ?? record.names })
      }
      await saveNotCopied(packNotCopied(left))
      notifyAll()
    },

    dismissNotCopied: async () => {
      await saveNotCopied(null)
      notifyAll()
    },

    setAsideSources: async () => {
      const r = await rootOrThrow()
      const old = await readFileIn(r, SOURCES_FILE)
      let n = 1
      let name = `${SOURCES_FILE}.damaged`
      while (await r.getFileHandle(name).then(() => true, () => false)) name = `${SOURCES_FILE}.damaged-${++n}`
      await writeFileIn(r, name, old)
      await r.removeEntry(SOURCES_FILE)
      notifySourcesAll()
    },

    list: async () => {
      const r = await root()
      if (r === null) return [] // needsReconnect is set; the dialog shows Reconnect
      return listAll(r)
    },

    read: async (fileName) => {
      const r = await rootOrThrow()
      const loc = await dirFor(r, fileName, false)
      if (loc === null) throw new Error(`no such library item: ${fileName}`)
      return readFileIn(loc.dir, loc.base)
    },

    write: async (fileName, bytes) => {
      const r = await rootOrThrow()
      const loc = await dirFor(r, fileName, true)
      if (loc === null) throw new Error(`cannot create folder for: ${fileName}`)
      await writeFileIn(loc.dir, loc.base, bytes)
      requestPersistOnce()
      notifyAll()
    },

    remove: async (fileName) => {
      const r = await rootOrThrow()
      const loc = await dirFor(r, fileName, false)
      // Deleting an already-absent file is not an error — the caller's goal
      // ("this name is gone") is already satisfied. Same posture as the
      // desktop shell's library_delete (main.rs).
      if (loc === null) return
      try {
        await loc.dir.removeEntry(loc.base)
      } catch (err) {
        if (!isNotFound(err)) throw err
        return
      }
      notifyAll()
    },

    readThumbnail: async (key) => {
      validateThumbKey(key)
      const r = await root()
      if (r === null) return null
      const thumbs = await subdir(r, THUMB_DIR, false)
      if (thumbs === null) return null
      try {
        const png = await readFileIn(thumbs, `${key}.png`)
        // An empty file is a write or a sync cut short, not a picture.
        return png.length === 0 ? null : png
      } catch {
        return null // absent = cache miss, never an error
      }
    },

    writeThumbnail: async (key, png) => {
      validateThumbKey(key)
      const r = await rootOrThrow()
      const thumbs = await subdir(r, THUMB_DIR, true)
      if (thumbs === null) throw new Error('cannot create thumbnail cache')
      await writeFileIn(thumbs, `${key}.png`, png)
    },

    readSources: async () => {
      const r = await root()
      if (r === null) return null
      try {
        return await readFileIn(r, SOURCES_FILE)
      } catch (err) {
        if (isNotFound(err)) return null
        throw err
      }
    },

    writeSources: (source, entry) => {
      const run = async (): Promise<void> => {
        const r = await rootOrThrow()
        let current: Uint8Array | null = null
        try {
          current = await readFileIn(r, SOURCES_FILE)
        } catch (err) {
          if (!isNotFound(err)) throw err
        }
        await writeFileIn(r, SOURCES_FILE, mergeSourceEntry(current, source, entry))
        notifySourcesAll()
      }
      // `sourcesWrites` orders this tab's writes; the Web Lock keeps another
      // tab from reading the file between this read and its write.
      const locked = async (): Promise<void> => {
        const locks = typeof navigator !== 'undefined' ? navigator.locks : undefined
        if (!locks || typeof locks.request !== 'function') return run()
        await locks.request(SOURCES_LOCK, run)
      }
      const next = sourcesWrites.then(locked, locked)
      sourcesWrites = next.catch(() => {})
      return next
    },

    readSourceCache: async (key) => {
      validateSourceCacheKey(key)
      const r = await root()
      if (r === null) return null
      const cache = await subdir(r, SOURCES_CACHE_DIR, false)
      if (cache === null) return null
      try {
        return await readFileIn(cache, key)
      } catch {
        return null // absent = cache miss, never an error
      }
    },

    writeSourceCache: async (key, bytes) => {
      validateSourceCacheKey(key)
      const r = await rootOrThrow()
      const cache = await subdir(r, SOURCES_CACHE_DIR, true)
      if (cache === null) throw new Error('cannot create the source cache')
      await writeFileIn(cache, key, bytes)
    },

    removeSourceCache: async (key) => {
      validateSourceCacheKey(key)
      const r = await root()
      if (r === null) return
      const cache = await subdir(r, SOURCES_CACHE_DIR, false)
      if (cache === null) return
      try {
        await cache.removeEntry(key)
      } catch (err) {
        if (!isNotFound(err)) throw err
      }
    },

    subscribeSources: (l) => {
      sourceListeners.add(l)
      return () => sourceListeners.delete(l)
    },

    editingNames: async () => {
      const locks = typeof navigator !== 'undefined' ? navigator.locks : undefined
      if (!locks || typeof locks.query !== 'function') return []
      const state = await locks.query()
      return (state.held ?? [])
        .map((h) => h.name ?? '')
        .filter((n) => n.startsWith(EDIT_LOCK_PREFIX))
        .map((n) => n.slice(EDIT_LOCK_PREFIX.length))
    },

    reveal: () => Promise.reject(new Error('reveal is not available in the browser')),

    itemPath: () => Promise.resolve(null),

    nameForPath: () => Promise.resolve(null),

    capabilities: () => ({
      canReveal: false,
      canChooseFolder: deps.pickDirectory !== null,
      canDownload: true,
    }),

    webStorage: async () => {
      await loadConfig()
      // list() is what actually probes permission; report the flag it set.
      return { mode, needsReconnect }
    },

    reconnect: async () => {
      await loadConfig()
      if (mode !== 'folder' || folderHandle === null) return true
      const ok = await ensureFolderPermission(folderHandle)
      if (ok) notifyAll()
      return ok
    },

    useBrowserStorage: async () => {
      await loadConfig()
      mode = 'browser'
      needsReconnect = false
      await configSet(deps.idb, KEY_MODE, 'browser')
      notifyAll()
    },

    subscribe: (l) => {
      listeners.add(l)
      return () => listeners.delete(l)
    },
  }
}
