/* oxlint-disable lingui/no-unlocalized-strings -- storage and file names, log lines, and the English detail of refusals: errorCopy.ts words a refusal for a person from its name and args, and an unreadable row's reason stays English inside a translated frame. */
/**
 * The web build's plugin install store, in the origin-private file system.
 * It keeps the layout the desktop store keeps on disk, under `plugins/`:
 *
 *   <id>/hew-plugin.json    the manifest the user consented to, as written
 *   <id>/installed.json     the record
 *   <id>/files/...          the package's files
 *   <id>/previous/          the version before, with the same layout
 *   .staging/<id>-<token>/  an install being written; ignored by `list`
 *
 * The checks (the package reader, the manifest parser, the consent payload,
 * the Hew version range, dependencies) run in the kernel through five
 * exports, so the desktop and the web agree; this file keeps the files and
 * the record rules of `store.rs`: a fresh install is enabled with the
 * manifest's permissions as its grant and may not start with Hew until the
 * user first turns it on; an update keeps the enabled state, the data
 * version, unknown fields and the optional grants still declared; turning a
 * plugin off turns off the plugins that need it; uninstall is refused while
 * an enabled plugin needs it; a record from a newer Hew is listed as
 * unreadable and never rewritten.
 *
 * OPFS has no rename that works everywhere, so a change is copy then swap:
 * the new arrangement is written whole into `.staging/`, then the installed
 * folder is copied whole to `.staging/<id>-<token>.old` (its record last),
 * removed, and the new arrangement copied into place with its record last. A
 * failure part way puts the `.old` copy back; if even that is cut short, the
 * folder has no record and the `.old` copy holds a complete record, so the
 * next locked call restores it. `<id>/storage.json` belongs to the plugin id:
 * it is carried across an update and a rollback and goes with an uninstall.
 *
 * The `.old` rules. A `.old` copy is a restore source only when it holds a
 * complete record and the intent marker `.swap-intent`, which the swap writes
 * after the copy is whole and before it removes the installed folder, so a
 * copy cut short is never mistaken for one. Only a completed swap or a
 * completed recovery removes a `.old` copy of an installed plugin, and an
 * uninstall removes the plugin's copies before the folder, so an interrupted
 * uninstall leaves the plugin installed, never half-removed and restorable.
 * A swap that finds the folder healthy first removes the id's older copies,
 * which can only be leftovers. Staging a package never touches a `.old`.
 *
 * What a plugin keeps that is not its package lives beside `plugins/`, in
 * `plugin-data/<id>/` (per-document storage under `documents/`), as the
 * desktop keeps it: no install, update or rollback touches it, every write
 * refuses `not_installed` for a plugin with no record, one quota covers the
 * tree, and an uninstall removes it before anything else, so an uninstall
 * cut short leaves the plugin installed rather than data kept for a plugin
 * that is gone (and a recovery restores only `plugins/`, never the data).
 *
 * Every change runs under the Web Lock `hew-plugins`, so two tabs cannot
 * interleave; with no Web Locks a change is refused.
 *
 * A store's first `list()` also sweeps: `plugin-data/<id>/` and the
 * `hew.plugin.<id>/` keys of every id with no folder in `plugins/` are
 * removed and logged (`sweep`). It runs only under the lock, after a
 * recovery that finished, and removes nothing unless everything it looks at
 * could be read and no swap is left unfinished.
 *
 * Dependencies are injected so the tests run on an in-memory file system.
 */

import { appVersionString } from '../buildInfo'
import { compareVersions } from '../io/followPolicy'
import { readFileIn, subdir, writeFileIn } from '../io/opfs'
import { sha256Hex } from '../library/itemFiles'
import { RemoteFetchError, type RemoteFetcher } from '../library/remoteFetcher'
import { PluginError, toPluginError } from './pluginError'
import {
  blockedError,
  blockFor,
  CACHE_DIR,
  fetchRefusal,
  installedStates,
  listedFileUrl,
  listSource,
  readCachedList,
  type CachedList,
} from './pluginIndex'
import { catalogPath } from './pluginLangLoad'
import { enabledDependents, missingRequirements } from './requires'
import { isLocaleTag, MAX_CATALOG_BYTES, readCatalog, type Messages } from './pluginLocale'
import { withoutNetwork } from './permissionCopy'
import { cleanText, compareCodePoints } from './pluginText'
import { storedZip, storedZipSize } from './storedZip'
import { blockOf, isDeveloperFolder, type Blocked, type EnableBlock, type RollbackBlock, ConsentPayload, InstallSource, Installed, Listed, PendingView, PermissionLine, PluginManifest } from './types'

/** The package's `en` and default catalogs for the consent sheet, as the
 *  JSON the kernel takes, or undefined when there are none. One that is
 *  missing, over a limit or malformed is left out; it never fails an
 *  install (D31). */
function consentCatalogs(manifest: PluginManifest, files: ReadonlyMap<string, Uint8Array>): string | undefined {
  const locales = manifest.locales
  if (typeof locales?.catalogs !== 'string' || typeof locales.default !== 'string') return undefined
  const found: Messages[] = []
  for (const tag of locales.default === 'en' ? ['en'] : ['en', locales.default]) {
    if (!isLocaleTag(tag)) continue
    const bytes = files.get(catalogPath(locales.catalogs, tag))
    if (bytes === undefined || bytes.byteLength > MAX_CATALOG_BYTES) continue
    const read = readCatalog(decoder.decode(bytes))
    if ('messages' in read) found.push(read.messages)
  }
  return found.length === 0 ? undefined : JSON.stringify(found)
}

/** The kernel's plugin exports, as the page calls them. */
export interface PluginWasm {
  plugin_package_from_zip(bytes: Uint8Array): string
  plugin_consent(
    manifestJson: string,
    sourceJson: string,
    previousInstalledJson?: string,
    previousManifestJson?: string,
    signer?: string,
    /** The package's `en` and default catalogs, a JSON array of flat
     *  objects of text, `en` first (M5 Q1). */
    catalogsJson?: string,
  ): string
  plugin_manifest_parse(text: string): string
  plugin_hew_version_ok(manifestJson: string, running: string): boolean
  plugin_install_check(manifestJson: string, sourceJson: string, running: string, installedJson: string): void
  /** What changing a plugin's grant would add and warn of: `{ added:
   *  [{ name, text }], warnings: [text] }`. Absent from a kernel without it. */
  plugin_grant_lines?(manifestJson: string, installedJson: string, grantJson: string, optionalJson: string): string
  /** The view of a plugin list (`IndexView` without `fetchedAt`, `stale`
   *  false); `listJson` undefined when nothing is cached. A list that does
   *  not parse throws `plugin_list_invalid: ...`. */
  plugin_list_view?(listJson: string | undefined, installedJson: string, running: string): string
  /** The version a stage request takes: `{ id, version, source, commit?,
   *  package, sha256, bytes }`, or throws `install_blocked: ...` or
   *  `install_not_on_list: ...`. */
  plugin_list_stage?(listJson: string, installedJson: string, running: string, id: string, version: string): string
}

export interface WebPluginDeps {
  /** The kernel's exports (production: the loaded module). */
  wasm: () => Promise<PluginWasm>
  /** OPFS root provider (production: `navigator.storage.getDirectory()`). */
  opfsRoot?: () => Promise<FileSystemDirectoryHandle>
  /** Change notices to other tabs, or null where unsupported. */
  channel?: BroadcastChannel | null
  /** Where a plugin's small settings live, for `purge`; null for none. */
  storage?: Pick<Storage, 'length' | 'key' | 'removeItem'> | null
  now?: () => number
  /** A fresh 32-digit hex token. */
  token?: () => string
  /** The running Hew's version. */
  hewVersion?: () => string
  /** The lock manager (production: `navigator.locks`); null for none. */
  locks?: LockProvider | null
  /** Where the store says what it removed on its own (production: the
   *  console). */
  log?: (message: string) => void
  /** How the plugin list and its packages are fetched (production:
   *  `webFetcher()`). */
  fetcher?: RemoteFetcher
  /** The plugin list's address; empty turns the list off (production:
   *  `pluginListUrlFor(import.meta.env)`). */
  listUrl?: string
}

/** The part of `navigator.locks` the store uses. */
export interface LockProvider {
  request<T>(name: string, callback: () => Promise<T>): Promise<T>
}

/** A plugin's saved data, as the host and the page call it. */
export interface WebPluginStorage {
  storageGet(id: string, key: string): Promise<string | null>
  storageSet(id: string, key: string, value: string): Promise<void>
  storageDelete(id: string, key: string): Promise<void>
  /** Every saved key, sorted. */
  storageList(id: string): Promise<string[]>
  /** Per-document storage: the same calls for one document, named by its
   *  `document_id` (the 36-character lowercase UUID form). */
  docStorageGet(id: string, docId: string, key: string): Promise<string | null>
  docStorageSet(id: string, docId: string, key: string, value: string): Promise<void>
  docStorageDelete(id: string, docId: string, key: string): Promise<void>
  docStorageList(id: string, docId: string): Promise<string[]>
}

export interface WebPluginStore {
  list(): Promise<Listed[]>
  stageFile(file: File): Promise<PendingView>
  /** Stages a copy of a folder the browser's folder picker gave the page:
   *  its files are walked under the package rules and caps, packed into a
   *  stored zip in memory, and read by the same package reader a file is.
   *  Recorded as a file install named after the folder; nothing is read
   *  from the folder again. */
  stageFolder(dir: FileSystemDirectoryHandle): Promise<PendingView>
  commit(token: string, accept: boolean): Promise<Installed | null>
  /** `shown` is `recordFingerprint` of the record the person was shown when
   *  turning a plugin on; the call refuses `plugin_changed` if it differs. */
  setEnabled(id: string, enabled: boolean, shown?: string): Promise<string[]>
  /** `shown` is the dependents the person was told would be turned off; the
   *  call refuses `plugin_changed` if it would turn off any other. */
  uninstall(id: string, shown?: readonly string[]): Promise<void>
  /** The consent sheet for `token` is open. True when the install can still
   *  be made: it is then held and does not expire. False when it is unknown,
   *  replaced, expired before it was held, or what is installed changed. */
  holdPending(token: string): Promise<boolean>
  /** `shown` is `rollbackFingerprint` of the two records the person was
   *  shown; the call refuses `plugin_changed` if either differs. */
  rollback(id: string, shown?: string): Promise<Installed>
  /** The record and manifest `rollback` would restore. */
  previous(id: string): Promise<{ installed: Installed; manifest: PluginManifest }>
  /**
   * Replaces plugin `id`'s grant: `grant` from its manifest's `permissions`,
   * `optional` from its `optionalPermissions`; a name the manifest does not
   * declare is refused `unknown_permission`. It only writes: whoever widens a
   * grant asks the person first (`grantLines` has the lines to show). Runs
   * under the plugin lock, resolves with the record as stored afterwards and
   * tells every window the store changed.
   */
  setGrant(id: string, grant: string[], optional: string[]): Promise<Installed>
  /** What changing the grant of plugin `id` to `grant` and `optional` would
   *  add, in the kernel's own words (`plugin_grant_lines`): nothing for a
   *  change that only takes away. */
  grantLines(id: string, grant: string[], optional: string[]): Promise<{ added: PermissionLine[]; warnings: string[] }>
  /** One package file by served path. With `maxBytes`, a larger one is
   *  refused `package_too_large` by its size, without being read. */
  readFile(id: string, rel: string, maxBytes?: number): Promise<Uint8Array>
  onChanged(fn: () => void): () => void
  /** Stages the listed version of `id` that the cached list offers: fetched,
   *  checked against its size, hash, id and version, then staged like a
   *  file. Finished with `commit`. */
  stageIndex(id: string, version: string): Promise<PendingView>
  /** Writes (a block) or clears (null) the record's `blocked`. Answers
   *  whether the record changed, and tells every window when it did. */
  setBlocked(id: string, blocked: Blocked | null): Promise<boolean>
  /** Says that something this store's readers show has changed, here and in
   *  other tabs, as a change of its own does: a newly fetched plugin list. */
  announce(): void
  /** The same four calls the module exports, on this store's file system,
   *  channel and lock. */
  storage: WebPluginStorage
}

const LOCK_NAME = 'hew-plugins'
const STORAGE_FILE = 'storage.json'
const MAX_STORAGE_BYTES = 5 * 1024 * 1024
const MAX_STORAGE_KEY_BYTES = 256
const PLUGINS_DIR = 'plugins'
/** What a plugin keeps beside its package, at the OPFS root. */
const DATA_DIR = 'plugin-data'
const DOCUMENTS_DIR = 'documents'
/** The running total of a plugin's data tree, for its quota. */
const USAGE_FILE = 'usage.json'
/** The most a plugin may keep in `plugin-data/<id>/`. */
const MAX_PLUGIN_DATA_BYTES = 50 * 1024 * 1024
/** What a file counts toward that quota at the least, whatever its size. */
const MIN_FILE_COST = 4096
/** More entries than this and the tree is over its quota whatever they hold. */
const MAX_TREE_ENTRIES = MAX_PLUGIN_DATA_BYTES / MIN_FILE_COST + 64
const STAGING = '.staging'
const MANIFEST_FILE = 'hew-plugin.json'
const INSTALLED_FILE = 'installed.json'
const FILES = 'files'
/** Written into a `.old` copy once it is whole, before the folder it copies
 *  is removed; a copy without it is never restored from. */
const SWAP_INTENT = '.swap-intent'
const PREVIOUS = 'previous'
const CHANNEL = 'hew-plugins'
const KEY_PREFIX = 'hew.plugin.'
/** The record format this build writes and reads. */
const SCHEMA = 1
const PENDING_TTL_MS = 10 * 60 * 1000
const MAX_PACKAGE_BYTES = 64 << 20
/** The package reader's other caps (`crates/plugin-host/src/package.rs`),
 *  applied to a folder before anything in it is read. */
const MAX_PACKAGE_ENTRIES = 4096
const MAX_ENTRY_BYTES = 32 << 20
const MAX_PATH_BYTES = 1024
/** The deepest a folder may nest: every name is at least one character and a
 *  slash, so a path of at most `MAX_PATH_BYTES` cannot reach further. */
const MAX_FOLDER_DEPTH = MAX_PATH_BYTES >> 1
const RESERVED_FIRST_LABEL = 'hew'
/** Names Windows opens as a device; mirrors `is_device_label` in `plugin-manifest`. */
const DEVICE_LABEL = /^(?:con|prn|aux|nul|com[0-9]|lpt[0-9])$/

const KNOWN_RECORD_KEYS = new Set([
  'schema',
  'id',
  'version',
  'source',
  'installed_at_ms',
  'grant',
  'optional_granted',
  'enabled',
  'startup_allowed',
  'data_version',
  'signer',
  // Where this version came from and what the list said of it: never the
  // next version's.
  'blocked',
  'package_sha256',
  'index_commit',
])

/** True when this browser can host the store at all. */
export function webPluginsSupported(): boolean {
  return (
    typeof navigator !== 'undefined' &&
    typeof navigator.storage !== 'undefined' &&
    typeof navigator.storage.getDirectory === 'function'
  )
}

/** The plugin id grammar of `plugin-manifest`: dotted labels of lowercase
 *  letters, digits and hyphens, not Hew's own first label, and not a
 *  Windows device name as the first label. Checked
 *  before an id is used as a folder name. */
export function validPluginId(id: string): boolean {
  if (id.length === 0 || id.length > 128) return false
  const labels = id.split('.')
  return (
    labels.length >= 2 &&
    labels[0] !== RESERVED_FIRST_LABEL &&
    !DEVICE_LABEL.test(labels[0]) &&
    labels.every((l) => /^[a-z0-9][a-z0-9-]{0,62}$/.test(l))
  )
}

/** Whether `doc` is a document id in the form the `.hew` manifest's
 *  `document_id` takes: lowercase hexadecimal in groups of 8, 4, 4, 4 and
 *  12, joined by hyphens. */
export function validDocumentId(doc: string): boolean {
  return typeof doc === 'string' && /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/.test(doc)
}

function checkedId(id: string): string {
  if (!validPluginId(id)) {
    const labels = id.split('.')
    if (labels.length >= 2 && DEVICE_LABEL.test(labels[0])) {
      throw new PluginError(
        'invalid_id',
        `"${id}" begins with a name Windows reserves for devices (the part before the first dot, such as con, aux, nul, com1 or lpt1), so Windows cannot use it as a folder name. Start the id with another label, like "com.example.myplugin".`,
      )
    }
    throw new PluginError('invalid_id', `"${id}" is not a plugin id Hew accepts.`)
  }
  return id
}

/** A package path as the kernel accepts it, for reading a file back out. */
function checkedRel(rel: string): string[] {
  const segments = rel.split('/')
  const ok =
    rel !== '' &&
    rel.length <= 1024 &&
    /^[\x20-\x7e]+$/.test(rel) &&
    !/[\\:]/.test(rel) &&
    segments.every((s) => s !== '' && s !== '.' && s !== '..')
  if (!ok) throw new PluginError('package_path_invalid', `The package holds "${rel}", which is not a file name Hew accepts.`, { path: rel })
  return segments
}

class Unreadable extends Error {
  /** A folder with no record at all: an install that never finished. It is
   *  not someone else's data, so it may be replaced or removed. */
  constructor(
    message: string,
    readonly incomplete = false,
    /** Set when the record reads and only the stored manifest is refused,
     *  as after a rule became stricter: such a plugin may be installed over,
     *  keeping this record's settings and the saved data. */
    readonly replaceable: Installed | null = null,
  ) {
    super(message)
  }
}

const INCOMPLETE_REASON = 'it was not finished installing; remove it, or install the plugin again'

/** Same JSON value, whatever the key order. */
function sameJson(a: unknown, b: unknown): boolean {
  const canon = (v: unknown): unknown =>
    Array.isArray(v)
      ? v.map(canon)
      : v !== null && typeof v === 'object'
        ? Object.fromEntries(Object.entries(v as object).sort(([x], [y]) => (x < y ? -1 : 1)).map(([k, x]) => [k, canon(x)]))
        : v
  return JSON.stringify(canon(a)) === JSON.stringify(canon(b))
}

function notInstalled(id: string): PluginError {
  return new PluginError('not_installed', `"${id}" is not installed.`, { id })
}

function unreadableError(id: string, reason: string): PluginError {
  return new PluginError(
    'installed_unreadable',
    `Hew cannot read the record of "${id}" (${reason}). A newer Hew may have written it; it is left as it is.`,
    { id, reason },
  )
}

function isNotFound(err: unknown): boolean {
  return (
    (typeof DOMException !== 'undefined' && err instanceof DOMException && err.name === 'NotFoundError') ||
    (err instanceof Error && err.message.includes('NotFound'))
  )
}

async function removeIn(dir: FileSystemDirectoryHandle, name: string): Promise<void> {
  try {
    await dir.removeEntry(name, { recursive: true })
  } catch (e) {
    if (!isNotFound(e)) throw e
  }
}

async function mkdir(dir: FileSystemDirectoryHandle, name: string): Promise<FileSystemDirectoryHandle> {
  return dir.getDirectoryHandle(name, { create: true })
}

async function writeNested(dir: FileSystemDirectoryHandle, rel: string, bytes: Uint8Array): Promise<void> {
  const segments = rel.split('/')
  let at = dir
  for (const s of segments.slice(0, -1)) at = await mkdir(at, s)
  await writeFileIn(at, segments[segments.length - 1], bytes)
}

/** Copies a folder tree. `skip` names top-level entries to leave out;
 *  `last` names a top-level file written after everything else. */
async function copyTree(
  from: FileSystemDirectoryHandle,
  to: FileSystemDirectoryHandle,
  opts: { skip?: string; last?: string } = {},
): Promise<void> {
  const entries: [string, FileSystemHandle][] = []
  for await (const entry of from.entries()) entries.push(entry as [string, FileSystemHandle])
  const ordered = entries.filter(([n]) => n !== opts.skip)
  ordered.sort(([a], [b]) => Number(a === opts.last) - Number(b === opts.last))
  for (const [name, handle] of ordered) {
    if (handle.kind === 'directory') {
      await copyTree(handle as FileSystemDirectoryHandle, await mkdir(to, name))
    } else {
      await writeFileIn(to, name, await readFileIn(from, name))
    }
  }
}

/** True when `dir` holds a file called `name`. */
async function hasFile(dir: FileSystemDirectoryHandle, name: string): Promise<boolean> {
  try {
    await dir.getFileHandle(name)
    return true
  } catch {
    return false
  }
}

/** True when `dir` holds a record that parses as a JSON object. A file that
 *  exists is not enough: a write cut short leaves an empty one. */
async function hasRecord(dir: FileSystemDirectoryHandle): Promise<boolean> {
  try {
    const value: unknown = JSON.parse(decoder.decode(await readFileIn(dir, INSTALLED_FILE)))
    return typeof value === 'object' && value !== null && !Array.isArray(value)
  } catch {
    return false
  }
}

/** The folder `name` in `parent`, or null when there is none. Unlike
 *  `subdir`, any other failure throws. */
async function dirIfPresent(parent: FileSystemDirectoryHandle, name: string): Promise<FileSystemDirectoryHandle | null> {
  try {
    return await parent.getDirectoryHandle(name)
  } catch (e) {
    if (isNotFound(e)) return null
    throw e
  }
}

async function entriesOf(dir: FileSystemDirectoryHandle): Promise<[string, FileSystemHandle][]> {
  const out: [string, FileSystemHandle][] = []
  for await (const entry of dir.entries()) out.push(entry as [string, FileSystemHandle])
  return out
}

/** Whether a record's bytes parse as a JSON object. */
function isRecordObject(bytes: Uint8Array | null): boolean {
  if (bytes === null) return false
  try {
    const value: unknown = JSON.parse(decoder.decode(bytes))
    return typeof value === 'object' && value !== null && !Array.isArray(value)
  } catch {
    return false
  }
}

/**
 * Whether a swap is unfinished: an entry of `.staging/` holds the swap's
 * intent marker, a `previous/`, or is a `.old` copy with anything in it,
 * while its plugin folder is missing or has no record. Every read throws on
 * failure.
 */
async function swapUnfinished(plugins: FileSystemDirectoryHandle): Promise<boolean> {
  const staging = await dirIfPresent(plugins, STAGING)
  if (staging === null) return false
  for (const [name, handle] of await entriesOf(staging)) {
    const id = /^(.+)-[0-9a-f]{32}(\..*)?$/.exec(name)?.[1]
    if (handle.kind !== 'directory' || id === undefined || !validPluginId(id)) continue
    const entry = await dirIfPresent(staging, name)
    if (entry === null) continue
    const inside = (await entriesOf(entry)).map(([n]) => n)
    if (!inside.includes(SWAP_INTENT) && !inside.includes(PREVIOUS) && !(name.endsWith('.old') && inside.length > 0)) continue
    const home = await dirIfPresent(plugins, id)
    if (home === null || !isRecordObject(await readOptional(home, INSTALLED_FILE))) return true
  }
  return false
}

/** A file's bytes, or null when there is none. */
async function readOptional(dir: FileSystemDirectoryHandle, name: string): Promise<Uint8Array | null> {
  try {
    return await readFileIn(dir, name)
  } catch (e) {
    if (isNotFound(e)) return null
    throw e
  }
}

/** Makes `dir/storage.json` a copy of `bytes`, or removes it when null. */
async function putStorage(dir: FileSystemDirectoryHandle, bytes: Uint8Array | null): Promise<void> {
  if (bytes === null) await removeIn(dir, STORAGE_FILE)
  else await writeFileIn(dir, STORAGE_FILE, bytes)
}

/** The `.old` copies of `id` in staging, by name. */
async function oldsOf(staging: FileSystemDirectoryHandle, id: string): Promise<string[]> {
  const out: string[] = []
  for await (const [name, handle] of staging.entries()) {
    if (handle.kind === 'directory' && name.startsWith(id + '-') && /^[0-9a-f]{32}\.old$/.test(name.slice(id.length + 1))) out.push(name)
  }
  return out
}

async function removeOlds(staging: FileSystemDirectoryHandle, id: string): Promise<void> {
  for (const name of await oldsOf(staging, id)) await removeIn(staging, name)
}

/** Puts `source` in place of `plugins/<id>`, copy then swap. The installed
 *  folder is first copied whole to `.staging/<id>-<token>.old`; only then is
 *  it removed and `source` copied in with its record last. A failure puts
 *  the `.old` copy back (or, with no installed folder before, leaves none);
 *  if that is cut short the `.old` copy stays, and `recover` finishes it. */
async function swapIn(
  plugins: FileSystemDirectoryHandle,
  staging: FileSystemDirectoryHandle,
  id: string,
  source: FileSystemDirectoryHandle,
  token: string,
): Promise<void> {
  const current = await subdir(plugins, id, false)
  const oldName = `${id}-${token}.old`
  let backup: FileSystemDirectoryHandle | null = null
  if (current !== null) {
    try {
      // A folder with a record is the plugin as it is, so any `.old` copy of
      // this id still lying about is a leftover and goes. A folder with none
      // is an unfinished install, and a copy beside it may be the only
      // complete one: those stay.
      if (await hasRecord(current)) await removeOlds(staging, id)
      await removeIn(staging, oldName)
      backup = await mkdir(staging, oldName)
      await copyTree(current, backup, { last: INSTALLED_FILE })
      // The copy is whole: from here on the folder may be removed, and this
      // marker says the copy is what to restore it from.
      await writeFileIn(backup, SWAP_INTENT, encoder.encode('1\n'))
    } catch (e) {
      await removeIn(staging, oldName).catch(() => undefined)
      throw e
    }
  }
  try {
    await removeIn(plugins, id)
    await copyTree(source, await mkdir(plugins, id), { last: INSTALLED_FILE })
  } catch (e) {
    try {
      // With nothing installed before, the half-written folder has no record
      // and lists as an unfinished install, which can be removed or replaced.
      if (backup !== null) {
        await removeIn(plugins, id)
        await copyTree(backup, await mkdir(plugins, id), { skip: SWAP_INTENT, last: INSTALLED_FILE })
        await removeIn(staging, oldName)
      }
    } catch {
      /* the original failure is the one to report; `recover` finishes the undo */
    }
    throw e
  }
  if (backup !== null) await removeIn(staging, oldName).catch(() => undefined)
}

const encoder = new TextEncoder()
const decoder = new TextDecoder('utf-8', { fatal: true })

/** What a confirmation shows of a record, for the call that acts on it to
 *  compare: the version, what it was granted, and when it was installed (so
 *  an install of the same version over itself counts as a change too). */
export function recordFingerprint(r: Installed): string {
  return JSON.stringify([r.version, [...r.grant].sort(), [...r.optional_granted].sort(), r.installed_at_ms])
}

/** The same for a rollback: the installed record and the one it would restore. */
export function rollbackFingerprint(current: Installed, previous: Installed): string {
  return JSON.stringify([recordFingerprint(current), recordFingerprint(previous)])
}

function pluginChanged(): PluginError {
  return new PluginError('plugin_changed', 'The plugin changed while Hew was asking. Try again.')
}

function recordBytes(record: Installed): Uint8Array {
  return encoder.encode(JSON.stringify(record, null, 2) + '\n')
}

/** Reads and checks a record. Throws `Unreadable` with a reason. */
function dropNetwork(id: string, names: string[]): string[] {
  const kept = withoutNetwork(names)
  // oxlint-disable-next-line lingui/no-unlocalized-strings -- a log line.
  if (kept.length !== names.length) console.warn(`plugin ${id}: dropped a stored network permission grant`)
  return kept
}

function parseRecord(id: string, bytes: Uint8Array): Installed {
  let value: unknown
  try {
    value = JSON.parse(decoder.decode(bytes))
  } catch (e) {
    throw new Unreadable(e instanceof Error ? e.message : 'it is not JSON')
  }
  if (typeof value !== 'object' || value === null || Array.isArray(value)) throw new Unreadable('it is not a record')
  const o = value as Record<string, unknown>
  if (typeof o.schema !== 'number') throw new Unreadable('no record format')
  if (o.schema > SCHEMA) throw new Unreadable(`record format ${o.schema}`)
  const strings = (v: unknown): v is string[] => Array.isArray(v) && v.every((x) => typeof x === 'string')
  const source = o.source as { kind?: unknown } | null
  if (
    typeof o.id !== 'string' ||
    typeof o.version !== 'string' ||
    typeof source !== 'object' ||
    source === null ||
    typeof source.kind !== 'string' ||
    typeof o.installed_at_ms !== 'number' ||
    !strings(o.grant) ||
    typeof o.enabled !== 'boolean' ||
    typeof o.data_version !== 'number'
  ) {
    throw new Unreadable('a field is missing or the wrong kind')
  }
  if (o.id !== id) throw new Unreadable(`it names "${o.id}"`)
  const optional = o.optional_granted === undefined ? [] : o.optional_granted
  if (!strings(optional)) throw new Unreadable('optional_granted is not a list')
  return {
    ...(o as Installed),
    // An earlier build granted `network:` permissions, which Hew does not have.
    grant: dropNetwork(id, o.grant),
    optional_granted: dropNetwork(id, optional),
    startup_allowed: o.startup_allowed === true,
    signer: typeof o.signer === 'string' ? o.signer : null,
  }
}

interface Pending {
  id: string
  files: Map<string, Uint8Array>
  source: InstallSource
  consent: ConsentPayload
  manifest: PluginManifest
  previous: Installed | null
  /** The installed record as it was at stage time, to notice a change. */
  previousJson: string | null
  createdAt: number
  /** A consent sheet is open on it, so it does not expire. */
  held?: boolean
  /** What the record says this version was installed from. */
  origin: { package_sha256?: string; index_commit?: string }
}

/** Where a package being staged came from. */
type Origin =
  | { kind: 'file'; name: string }
  | { kind: 'folder'; name: string }
  | { kind: 'index'; id: string; url: string; version: string; commit?: string }

/** What `plugin_list_stage` answers. */
interface StageTarget {
  id: string
  version: string
  source: string
  commit?: string
  package: string
  sha256: string
  bytes: number
}

/** A record as the stale check compares it: a block that arrived while the
 *  sheet was open does not make the install stale. */
function comparable(record: Installed): string {
  const rest = { ...record }
  delete rest.blocked
  return JSON.stringify(rest)
}

const notOnList = (): PluginError => new PluginError('install_not_on_list', 'This version is no longer available.')

const hashMismatch = (): PluginError =>
  new PluginError('install_hash_mismatch', 'The download did not match the plugin list. Try again later.')

const entryMismatch = (): PluginError =>
  new PluginError('install_entry_mismatch', 'The plugin list has a mistake for this plugin. Try again later.')

/** Names Windows keeps for devices, with any extension; the package
 *  reader's `DEVICE_NAMES`. */
const DEVICE_NAMES = new Set([
  'CON', 'PRN', 'AUX', 'NUL', 'CONIN$', 'CONOUT$', 'CLOCK$',
  ...[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, '\u00b9', '\u00b2', '\u00b3'].flatMap((n) => [`COM${n}`, `LPT${n}`]),
])

/** One name in a folder, under the package reader's rules (`segment_ok`):
 *  printable ASCII, none of `\ : < > " | ? *`, no trailing dot or space,
 *  not a device name. */
export function folderNameOk(name: string): boolean {
  if (name === '' || name.endsWith('.') || name.endsWith(' ')) return false
  if (!/^[\x20-\x7e]+$/.test(name) || /[\\:<>"|?*\/]/.test(name)) return false
  const stem = name.split('.')[0].trimEnd()
  return !DEVICE_NAMES.has(stem.toUpperCase())
}

function folderRefused(path: string): PluginError {
  return new PluginError(
    'package_path_invalid',
    `The folder holds "${cleanText(path, 200)}", which is not a file name Hew accepts in a plugin. Use plain letters, digits, dots, dashes and underscores.`,
  )
}

/** What the too-large message names. */
const PACKAGE_LIMITS = { files: MAX_PACKAGE_ENTRIES, file_mb: MAX_ENTRY_BYTES >> 20, total_mb: MAX_PACKAGE_BYTES >> 20 }

function folderTooLarge(): PluginError {
  return new PluginError('package_too_large', 'This folder is too large to install as a plugin: at most 4,096 files, 32 MB in one file and 64 MB in all.', { what: 'folder', ...PACKAGE_LIMITS })
}

/**
 * The files of a folder the browser's picker gave the page, as a stored zip,
 * under the package reader's rules: every name checked, names that collide
 * ignoring case refused, and the entry, file and total caps measured on what
 * the browser reports before a byte is read, so an oversized folder is
 * refused without being read into memory. The kernel reads the result as it
 * reads any package and judges it again.
 */
export async function packFolder(dir: FileSystemDirectoryHandle): Promise<Uint8Array> {
  const files: { path: string; handle: FileSystemFileHandle; size: number }[] = []
  const folded = new Set<string>()
  let total = 0
  // Every entry counts, directories too, so a tree of empty folders (or a
  // listing that never ends) is cut off at the same cap as a package.
  let visited = 0
  const walk = async (at: FileSystemDirectoryHandle, prefix: string, depth: number): Promise<void> => {
    for await (const [name, handle] of at.entries()) {
      if (++visited > MAX_PACKAGE_ENTRIES || depth > MAX_FOLDER_DEPTH) throw folderTooLarge()
      const path = prefix + name
      if (!folderNameOk(name) || path.length > MAX_PATH_BYTES) throw folderRefused(path)
      const key = path.toLowerCase()
      if (folded.has(key)) throw folderRefused(path)
      folded.add(key)
      if (handle.kind === 'directory') {
        await walk(handle as FileSystemDirectoryHandle, `${path}/`, depth + 1)
        continue
      }
      if (handle.kind !== 'file') throw folderRefused(path)
      if (files.length + 1 > MAX_PACKAGE_ENTRIES) throw folderTooLarge()
      const fileHandle = handle as FileSystemFileHandle
      const size = (await fileHandle.getFile()).size
      total += size
      if (size > MAX_ENTRY_BYTES || total > MAX_PACKAGE_BYTES) throw folderTooLarge()
      files.push({ path, handle: fileHandle, size })
    }
  }
  await walk(dir, '', 1)
  const size = storedZipSize(files.map((f) => ({ nameBytes: f.path.length, size: f.size })))
  if (size > MAX_PACKAGE_BYTES) throw folderTooLarge()
  files.sort((a, b) => compareCodePoints(a.path, b.path))
  const entries: [string, Uint8Array][] = []
  let read = 0
  for (const f of files) {
    const changed = (): PluginError =>
      new PluginError('package_unreadable', `"${cleanText(f.path, 200)}" changed while Hew was reading the folder. Try again.`, { why: 'changed', path: f.path })
    const file = await f.handle.getFile()
    // The size is checked before any byte is read: a file that grew since it
    // was measured is refused unread.
    if (file.size !== f.size || read + file.size > MAX_PACKAGE_BYTES) throw changed()
    const bytes = await readCapped(file, f.size)
    if (bytes === null || bytes.length !== f.size) throw changed()
    read += bytes.length
    entries.push([f.path, bytes])
  }
  return storedZip(entries)
}

/**
 * The bytes of `file`, or null when it holds more than `cap`. `File.size` is
 * a snapshot taken when the file was handed over and the browser refuses to
 * read a file that changed since, but nothing here relies on that: the bytes
 * are read through a stream with a running count, and the read stops as soon
 * as the count passes `cap`, so at most `cap` plus one chunk is ever held.
 * Without a stream, the size is checked first and `arrayBuffer` is used.
 */
async function readCapped(file: File, cap: number): Promise<Uint8Array | null> {
  if (typeof file.stream !== 'function') {
    if (file.size > cap) return null
    const all = new Uint8Array(await file.arrayBuffer())
    return all.length > cap ? null : all
  }
  const reader = file.stream().getReader()
  const out = new Uint8Array(cap)
  let n = 0
  for (;;) {
    const { done, value } = await reader.read()
    if (done) break
    if (n + value.length > cap) {
      await reader.cancel().catch(() => undefined)
      return null
    }
    out.set(value, n)
    n += value.length
  }
  return n === cap ? out : out.slice(0, n)
}

/** The ids of a manifest's commands, as the manifest declares them. */
function commandIds(manifest: PluginManifest): string[] {
  const contributes = manifest.contributes as { commands?: unknown } | null | undefined
  const commands = contributes?.commands
  if (!Array.isArray(commands)) return []
  return commands.flatMap((c) => (typeof (c as { id?: unknown } | null)?.id === 'string' ? [(c as { id: string }).id] : []))
}

/**
 * The first namespaced command name (`<plugin-id>.<command-id>`) of
 * `manifest` that another installed plugin already declares, or null.
 * Command ids may hold dots, so `com.acme` with `tool.run` and
 * `com.acme.tool` with `run` are one name. Every installed plugin counts,
 * turned on or not, so turning one on later cannot collide either. The same
 * rule as `command_name_taken` in `crates/plugin-host`.
 */
export function commandNameTaken(
  manifest: PluginManifest,
  others: readonly { installed: { id: string }; manifest: PluginManifest }[],
): string | null {
  const taken = new Set<string>()
  for (const o of others) {
    if (o.installed.id === manifest.id) continue
    for (const id of commandIds(o.manifest)) taken.add(`${o.installed.id}.${id}`)
  }
  for (const id of commandIds(manifest)) {
    const name = `${manifest.id}.${id}`
    if (taken.has(name)) return name
  }
  return null
}

function checkCommandNames(manifest: PluginManifest, rows: readonly { installed: Installed; manifest: PluginManifest }[]): void {
  const name = commandNameTaken(manifest, rows)
  if (name !== null) {
    throw new PluginError(
      'command_name_taken',
      `Another installed plugin already has a command named "${cleanText(name, 256)}". Rename this plugin's command.`,
      { command: cleanText(name, 256) },
    )
  }
}

/** The name a folder install is recorded under: the folder's, cleaned. */
export function folderSourceName(dir: FileSystemDirectoryHandle): string {
  return cleanText(dir.name, 128) || 'folder'
}

export function makeWebPluginStore(deps: WebPluginDeps): WebPluginStore {
  const opfsRoot = deps.opfsRoot ?? (() => navigator.storage.getDirectory())
  const channel =
    deps.channel !== undefined ? deps.channel : typeof BroadcastChannel !== 'undefined' ? new BroadcastChannel(CHANNEL) : null
  const storage = deps.storage !== undefined ? deps.storage : typeof localStorage !== 'undefined' ? localStorage : null
  const now = deps.now ?? (() => Date.now())
  const newToken =
    deps.token ??
    (() => Array.from(crypto.getRandomValues(new Uint8Array(16)), (b) => b.toString(16).padStart(2, '0')).join(''))
  const hewVersion = deps.hewVersion ?? appVersionString
  const log = deps.log ?? ((message: string) => console.info(message))
  const listeners = new Set<() => void>()
  const pendings = new Map<string, Pending>()

  // A storage notice is for the host; only a change notice moves the pane.
  channel?.addEventListener?.('message', (ev?: MessageEvent) => {
    const data = ev?.data as { kind?: unknown } | undefined
    if (data?.kind === 'storage') return
    listeners.forEach((l) => l())
  })

  const notify = (): void => {
    listeners.forEach((l) => l())
    try {
      channel?.postMessage({ kind: 'changed' })
    } catch {
      /* a closed channel must never break a write */
    }
  }

  const locksOf = (): LockProvider | null => {
    if (deps.locks !== undefined) return deps.locks
    return typeof navigator !== 'undefined' && navigator.locks ? (navigator.locks as unknown as LockProvider) : null
  }

  // One change at a time, across tabs: every step below reads what an
  // earlier one wrote. Reads without Web Locks still queue within this tab.
  let tail: Promise<unknown> = Promise.resolve()
  // `recovered` is whether the recovery before `fn` finished under the lock;
  // false without Web Locks, where none runs.
  function run<T>(mutating: boolean, fn: (recovered: boolean) => Promise<T>): Promise<T> {
    const locks = locksOf()
    let out: Promise<T>
    if (locks === null) {
      if (mutating) {
        return Promise.reject(
          new PluginError(
            'locks_unavailable',
            'This browser cannot keep two tabs from changing plugins at the same time, so plugins cannot be changed here.',
          ),
        )
      }
      const unlocked = (): Promise<T> => fn(false)
      out = tail.then(unlocked, unlocked)
      tail = out.catch(() => undefined)
    } else {
      out = locks.request(LOCK_NAME, async () => fn(await recover()))
    }
    return out.catch((e) => {
      throw toPluginError(e)
    })
  }
  const serial = <T>(fn: () => Promise<T>): Promise<T> => run(true, fn)
  const reading = <T>(fn: (recovered: boolean) => Promise<T>): Promise<T> => run(false, fn)

  const pluginsDir = async (create: boolean): Promise<FileSystemDirectoryHandle | null> =>
    subdir(await opfsRoot(), PLUGINS_DIR, create)

  /** Finishes an undo a failed swap could not: a plugin folder with no record
   *  whose `.old` copy holds a complete one, and the swap's intent marker,
   *  gets that copy back. Best effort; a folder with no record and no such
   *  copy is left as it is, and no copy is removed but the one restored from
   *  (and, then, the id's other leftovers). False when a step failed; a true
   *  answer does not say that every folder could be restored. */
  async function recover(): Promise<boolean> {
    try {
      const plugins = await pluginsDir(false)
      const staging = plugins === null ? null : await subdir(plugins, STAGING, false)
      if (plugins === null || staging === null) return true
      const olds = new Map<string, string[]>()
      for await (const [name, handle] of staging.entries()) {
        const m = /^(.+)-[0-9a-f]{32}\.old$/.exec(name)
        if (m !== null && handle.kind === 'directory' && validPluginId(m[1])) olds.set(m[1], [...(olds.get(m[1]) ?? []), name])
      }
      for (const [id, names] of olds) {
        const folder = await subdir(plugins, id, false)
        if (folder !== null && (await hasRecord(folder))) continue
        for (const name of names) {
          const backup = await subdir(staging, name, false)
          if (backup === null || !(await hasFile(backup, SWAP_INTENT)) || !(await hasRecord(backup))) continue
          await removeIn(plugins, id)
          await copyTree(backup, await mkdir(plugins, id), { skip: SWAP_INTENT, last: INSTALLED_FILE })
          await removeOlds(staging, id)
          break
        }
      }
      return true
    } catch {
      /* a failed recovery changes nothing; the next locked call tries again */
      return false
    }
  }

  const storageApi = makeStorage({
    root: opfsRoot,
    post: (m) => {
      try {
        channel?.postMessage(m)
      } catch {
        /* a closed channel must never break a write */
      }
    },
    write: serial,
    read: reading,
  })

  /** One plugin's record and manifest from its folder. Throws `Unreadable`. */
  async function readIn(folder: FileSystemDirectoryHandle, id: string): Promise<{ installed: Installed; manifest: PluginManifest }> {
    let recordBytes: Uint8Array
    try {
      recordBytes = await readFileIn(folder, INSTALLED_FILE)
    } catch (e) {
      if (isNotFound(e)) throw new Unreadable(INCOMPLETE_REASON, true)
      throw new Unreadable('its record cannot be read')
    }
    const installed = parseRecord(id, recordBytes)
    let text: string
    try {
      text = decoder.decode(await readFileIn(folder, MANIFEST_FILE))
    } catch {
      throw new Unreadable('its manifest cannot be read')
    }
    let manifest: PluginManifest
    try {
      manifest = JSON.parse((await deps.wasm()).plugin_manifest_parse(text)) as PluginManifest
    } catch (e) {
      throw new Unreadable(toPluginError(e).message, false, installed)
    }
    if (manifest.id !== id) throw new Unreadable(`its manifest names "${manifest.id}"`)
    // Read all the same, but without what is never offered or shown.
    if (manifest.permissions !== undefined) manifest.permissions = withoutNetwork(manifest.permissions)
    if (manifest.optionalPermissions !== undefined) manifest.optionalPermissions = withoutNetwork(manifest.optionalPermissions)
    return { installed, manifest }
  }

  async function ids(plugins: FileSystemDirectoryHandle): Promise<string[]> {
    const out: string[] = []
    for await (const [name, handle] of plugins.entries()) {
      if (handle.kind === 'directory' && validPluginId(name)) out.push(name)
    }
    return out.sort()
  }

  /** Ids whose folder holds no record at all. */
  const incomplete = new Set<string>()
  /** The records of ids whose stored manifest alone is refused. */
  const refusedManifest = new Map<string, Installed>()

  async function listNow(): Promise<Listed[]> {
    const plugins = await pluginsDir(false)
    incomplete.clear()
    refusedManifest.clear()
    if (plugins === null) return []
    const out: Listed[] = []
    for (const id of await ids(plugins)) {
      const folder = await subdir(plugins, id, false)
      if (folder === null) continue
      try {
        const { installed, manifest } = await readIn(folder, id)
        let previousVersion: string | null = null
        let keptNewerVersion: string | null = null
        const prev = await subdir(folder, PREVIOUS, false)
        if (prev !== null) {
          try {
            const kept = (await readIn(prev, id)).installed.version
            const order = compareVersions(kept, installed.version)
            if (order < 0) previousVersion = kept
            if (order > 0) keptNewerVersion = kept
          } catch {
            previousVersion = null
            keptNewerVersion = null
          }
        }
        out.push({ kind: 'installed', installed, manifest, previous_version: previousVersion, kept_newer_version: keptNewerVersion })
      } catch (e) {
        if (!(e instanceof Unreadable)) throw e
        if (e.incomplete) incomplete.add(id)
        if (e.replaceable !== null) refusedManifest.set(id, e.replaceable)
        out.push({ kind: 'unreadable', id, reason: e.message })
      }
    }
    return out
  }

  const readable = async (): Promise<{ installed: Installed; manifest: PluginManifest }[]> =>
    (await listNow()).flatMap((l) => (l.kind === 'installed' ? [{ installed: l.installed, manifest: l.manifest }] : []))

  /** One installed plugin, with the refusals `store::installed` makes. */
  async function installedNow(id: string): Promise<{ installed: Installed; manifest: PluginManifest }> {
    checkedId(id)
    const plugins = await pluginsDir(false)
    const folder = plugins === null ? null : await subdir(plugins, id, false)
    if (folder === null) throw notInstalled(id)
    try {
      return await readIn(folder, id)
    } catch (e) {
      if (e instanceof Unreadable) throw unreadableError(id, e.message)
      throw e
    }
  }

  type Row = { installed: Installed; manifest: PluginManifest }

  /** The kernel's refusal of `manifest` against `rows`, or null. */
  async function refusalOf(manifest: PluginManifest, source: InstallSource, rows: readonly Row[]): Promise<PluginError | null> {
    const wasm = await deps.wasm()
    try {
      wasm.plugin_install_check(JSON.stringify(manifest), JSON.stringify(source), hewVersion(), JSON.stringify(rows))
      return null
    } catch (e) {
      return toPluginError(e)
    }
  }

  /** The requirements of `manifest` that `rows` do not meet, as the kernel
   *  judges each range: what `store::enable_block` answers. */
  async function unmetRequirements(manifest: PluginManifest, source: InstallSource, rows: readonly Row[]) {
    const names = missingRequirements(rows, manifest)
    const wrongVersion: string[] = []
    let error: PluginError | null = null
    for (const required of manifest.requires ?? []) {
      if (names.includes(required.id)) continue
      const refused = await refusalOf({ ...manifest, requires: [required] }, source, rows.filter((r) => r.installed.id === required.id))
      // Only the version range is asked about here; what else the check
      // says of an install does not stop an installed plugin turning on.
      if (refused?.refusal === 'dependency_missing') {
        wrongVersion.push(required.id)
        error = refused
      }
    }
    return { names, wrongVersion, error }
  }

  /** Refuses `dependency_missing` unless each plugin `manifest` requires is
   *  installed, on, and at a version its range admits. */
  async function checkCanEnable(manifest: PluginManifest, source: InstallSource): Promise<void> {
    if ((manifest.requires ?? []).length === 0) return
    const { names, error } = await unmetRequirements(manifest, source, await readable())
    if (names.length > 0) {
      throw new PluginError('dependency_missing', `This needs other plugins first: ${names.join(', ')}.`, { names })
    }
    if (error !== null) throw error
  }

  /** Why swapping in the kept copy `before` would be refused: `rollback`'s
   *  checks, in its order. */
  async function rollbackBlock(id: string, before: Row, rows: readonly Row[], list: CachedList | null): Promise<RollbackBlock | null> {
    const { installed, manifest } = before
    if (list !== null && !isDeveloperFolder(installed.source) && blockFor(list, id, installed.version) !== null) return { reason: 'blocked' }
    const refused = await refusalOf(manifest, installed.source, rows)
    if (refused !== null) {
      if (refused.refusal === 'hew_version_unsupported') return { reason: 'needs_hew' }
      if (refused.refusal === 'dependency_cycle') return { reason: 'dependency_cycle' }
      if (refused.refusal !== 'dependency_missing') return null
      const names: string[] = []
      for (const required of manifest.requires ?? []) {
        const one = await refusalOf({ ...manifest, requires: [required] }, installed.source, rows)
        if (one?.refusal === 'dependency_missing') names.push(required.id)
      }
      return { reason: 'needs_plugin', names }
    }
    const name = commandNameTaken(manifest, rows)
    return name === null ? null : { reason: 'command_name_taken', name }
  }

  /** The listed rows, each installed one saying what would be refused of its
   *  switch and Roll back. */
  async function listWithBlocks(): Promise<Listed[]> {
    const listed = await listNow()
    const rows = listed.flatMap((l) => (l.kind === 'installed' ? [{ installed: l.installed, manifest: l.manifest }] : []))
    const cached = await readCachedList(await opfsRoot())
    const plugins = await pluginsDir(false)
    const out: Listed[] = []
    for (const l of listed) {
      if (l.kind !== 'installed') {
        out.push(l)
        continue
      }
      const { installed, manifest } = l
      let enable_block: EnableBlock | null = null
      if (!installed.enabled && (manifest.requires ?? []).length > 0) {
        const { names, wrongVersion } = await unmetRequirements(manifest, installed.source, rows)
        if (names.length > 0 || wrongVersion.length > 0) enable_block = { reason: 'needs_plugin', names, wrong_version: wrongVersion }
      }
      let rollback_block: RollbackBlock | null = null
      if ((l.previous_version ?? l.kept_newer_version ?? null) !== null && plugins !== null) {
        const current = await subdir(plugins, installed.id, false)
        const previous = current === null ? null : await subdir(current, PREVIOUS, false)
        if (previous !== null) rollback_block = await rollbackBlock(installed.id, await readIn(previous, installed.id), rows, cached)
      }
      out.push({ ...l, enable_block, rollback_block })
    }
    return out
  }

  /** Turns off the turned-on plugins that require `id`, and answers their ids. */
  async function turnOffDependents(id: string): Promise<string[]> {
    const off = enabledDependents(await readable(), id)
    for (const dependent of off) {
      const { installed: record } = await installedNow(dependent)
      record.enabled = false
      await writeRecord(record)
    }
    return off
  }

  /** Writes an installed plugin's record. */
  async function writeRecord(record: Installed): Promise<void> {
    const plugins = await pluginsDir(false)
    const folder = plugins === null ? null : await subdir(plugins, record.id, false)
    if (folder === null) throw notInstalled(record.id)
    await writeFileIn(folder, INSTALLED_FILE, recordBytes(record))
  }

  /** Removes the staged installs of `id`. A `.old` copy is not one: it is a
   *  swap's restore source, and only `purge` (the plugin's end) removes it
   *  without a swap or a recovery. */
  async function clearStaging(plugins: FileSystemDirectoryHandle, id: string, withOlds = false): Promise<void> {
    const staging = await subdir(plugins, STAGING, false)
    if (staging === null) return
    const mine: string[] = []
    for await (const [name] of staging.entries()) {
      // `<id>-<32 hex digits>`, with an optional `.<suffix>`; another
      // plugin whose id starts the same way is not matched.
      if (!name.startsWith(id + '-') || !/^[0-9a-f]{32}(\..*)?$/.test(name.slice(id.length + 1))) continue
      if (name.endsWith('.old') && !withOlds) continue
      mine.push(name)
    }
    for (const name of mine) await removeIn(staging, name)
  }

  /** Removes everything the store keeps for `id`: its folder, its staging
   *  entries and its small settings. The one removal path uninstall takes;
   *  stores added later join it here. */
  async function purge(id: string): Promise<void> {
    checkedId(id)
    // The data first: an uninstall cut short after this leaves the plugin
    // installed and removable again, never data kept for a plugin that is
    // gone. `recover` restores only `plugins/`, so nothing brings it back.
    const data = await subdir(await opfsRoot(), DATA_DIR, false)
    if (data !== null) await removeIn(data, id)
    const plugins = await pluginsDir(false)
    if (plugins !== null) {
      // The `.old` copies first: with them gone, an uninstall cut short
      // leaves the plugin installed, and `recover` has nothing to restore.
      const staging = await subdir(plugins, STAGING, false)
      if (staging !== null) await removeOlds(staging, id)
      await removeIn(plugins, id)
      await clearStaging(plugins, id, true)
    }
    if (storage !== null) {
      const prefix = `${KEY_PREFIX}${id}/`
      const keys: string[] = []
      for (let i = 0; i < storage.length; i++) {
        const k = storage.key(i)
        if (k !== null && k.startsWith(prefix)) keys.push(k)
      }
      for (const k of keys) storage.removeItem(k)
    }
  }

  /** Set once a sweep has finished. */
  let swept = false

  /**
   * Removes what ids with no folder in `plugins/` left behind: their
   * `plugin-data/<id>/` and their `hew.plugin.<id>/` keys, one log line for
   * each id. Called only under the lock, after a recovery that finished.
   *
   * Everything is read before anything is removed, and a read that fails, a
   * `plugins/` that is not there (which is not an empty store) or an
   * unfinished swap removes nothing; the next `list()` tries again. Any
   * entry of `plugins/` named like a plugin keeps that id's data, whether
   * its record can be understood or is missing. It never throws.
   */
  async function sweep(): Promise<void> {
    if (swept) return
    const data = new Set<string>()
    const keys = new Map<string, string[]>()
    let dataRoot: FileSystemDirectoryHandle | null
    try {
      const root = await opfsRoot()
      const plugins = await dirIfPresent(root, PLUGINS_DIR)
      if (plugins === null) return
      // The plugin list's cache can make `plugins/` before anything is
      // installed; that is no more a store than a folder that is not there.
      const entries = await entriesOf(plugins)
      if (entries.length === 1 && entries[0][0] === CACHE_DIR) return
      const present = new Set<string>()
      for (const [name, handle] of entries) {
        if (!validPluginId(name)) continue
        present.add(name)
        if (handle.kind !== 'directory') continue
        // The record is read only to learn that it can be.
        const folder = await dirIfPresent(plugins, name)
        if (folder !== null) await readOptional(folder, INSTALLED_FILE)
      }
      if (await swapUnfinished(plugins)) return
      dataRoot = await dirIfPresent(root, DATA_DIR)
      if (dataRoot !== null) {
        for (const [name, handle] of await entriesOf(dataRoot)) {
          if (handle.kind === 'directory' && validPluginId(name) && !present.has(name)) data.add(name)
        }
      }
      if (storage !== null) {
        for (let i = 0; i < storage.length; i++) {
          const key = storage.key(i)
          if (key === null || !key.startsWith(KEY_PREFIX)) continue
          const slash = key.indexOf('/', KEY_PREFIX.length)
          if (slash < 0) continue
          const id = key.slice(KEY_PREFIX.length, slash)
          if (validPluginId(id) && !present.has(id)) keys.set(id, [...(keys.get(id) ?? []), key])
        }
      }
    } catch {
      log('Leftover plugin data was left in place: the plugin store could not be read.')
      return
    }
    let finished = true
    for (const id of [...new Set([...data, ...keys.keys()])].sort()) {
      try {
        if (dataRoot !== null && data.has(id)) await removeIn(dataRoot, id)
        for (const key of keys.get(id) ?? []) storage?.removeItem(key)
        log(`Removed the saved data of "${id}", which is not installed.`)
      } catch {
        finished = false
        log(`Hew could not clear everything "${id}" left behind; it will try again.`)
      }
    }
    swept = finished
  }

  function recordFor(p: Pending, at: number): Installed {
    const prev = p.previous
    const startupNewly = p.consent.update?.startup_newly ?? false
    const declared = p.manifest.optionalPermissions ?? []
    const extra: Record<string, unknown> = {}
    if (prev !== null) for (const [k, v] of Object.entries(prev)) if (!KNOWN_RECORD_KEYS.has(k)) extra[k] = v
    const data = p.manifest.data as { version?: number } | undefined
    return {
      schema: SCHEMA,
      id: p.id,
      version: p.manifest.version,
      source: p.source,
      installed_at_ms: at,
      grant: [...(p.manifest.permissions ?? [])],
      optional_granted: prev === null ? [] : prev.optional_granted.filter((o) => declared.includes(o)),
      enabled: prev === null ? true : prev.enabled,
      startup_allowed: prev !== null && prev.startup_allowed && !startupNewly,
      data_version: prev === null ? (data?.version ?? 1) : prev.data_version,
      signer: null,
      ...extra,
      ...p.origin,
    }
  }

  /** Reads a stored zip with the kernel's package reader and stages it as
   *  coming from `from`. Called inside `serial`. */
  async function stagePackage(bytes: Uint8Array, from: Origin): Promise<PendingView> {
    const fromFolder = from.kind === 'folder'
    const wasm = await deps.wasm()
    let parsed: { manifest: PluginManifest; files: { path: string; offset: number; size: number }[] }
    try {
      parsed = JSON.parse(wasm.plugin_package_from_zip(bytes))
    } catch (e) {
      const err = toPluginError(e)
      // A folder copy is a zip only inside Hew; the person picked a folder.
      if (fromFolder && err.refusal === 'manifest_missing') {
        throw new PluginError('manifest_missing', 'This folder has no hew-plugin.json at its top level.')
      }
      throw err
    }

    // The kernel read the archive and says where each file's bytes are;
    // this takes exactly those ranges and reads nothing else of the zip.
    const files = new Map<string, Uint8Array>()
    for (const f of parsed.files) {
      const end = f.offset + f.size
      if (!Number.isSafeInteger(f.offset) || !Number.isSafeInteger(f.size) || f.offset < 0 || f.size < 0 || end > bytes.length) {
        throw new PluginError('package_unreadable', `This file is not a plugin package Hew can read (${f.path} is out of range).`, { why: 'unreadable' })
      }
      files.set(f.path, bytes.slice(f.offset, end))
    }
    // What is stored is the kernel-listed manifest file, and the manifest
    // the person consents to is read from those same bytes.
    const manifestBytes = files.get(MANIFEST_FILE)
    if (manifestBytes === undefined) throw new PluginError('manifest_missing', 'The package has no hew-plugin.json at its top level.')
    let manifest: PluginManifest
    try {
      manifest = JSON.parse(wasm.plugin_manifest_parse(decoder.decode(manifestBytes))) as PluginManifest
    } catch (e) {
      throw toPluginError(e)
    }
    if (!sameJson(manifest, parsed.manifest)) {
      throw new PluginError('package_unreadable', 'This file is not a plugin package Hew can read (its manifest is not the one it lists).', { why: 'unreadable' })
    }
    if (from.kind === 'index' && (manifest.id !== from.id || manifest.version !== from.version)) {
      throw entryMismatch()
    }
    const id = checkedId(manifest.id)
    // A picked file is checked against the cached list; a listed one was by
    // the stage call, and a folder copy is the author's own work.
    if (from.kind === 'file') {
      const list = await readCachedList(await opfsRoot())
      const block = list === null ? null : blockFor(list, id, manifest.version)
      if (block !== null) throw blockedError(block.reason)
    }
    const manifestJson = JSON.stringify(manifest)
    // The kernel is told the source it knows. A folder copy also carries
    // `origin` in the stored record, a field the kernel reader ignores and
    // the app reads back, so the row can say it was copied from a folder.
    const told: InstallSource =
      from.kind === 'index' ? { kind: 'index', id: from.id, url: from.url } : { kind: 'file', name: from.name }
    const sourceJson = JSON.stringify(told)
    const source: InstallSource = from.kind === 'folder' ? { kind: 'file', name: from.name, origin: 'folder' } : told
    const origin: Pending['origin'] = {
      ...(fromFolder ? {} : { package_sha256: await sha256Hex(bytes) }),
      ...(from.kind === 'index' && from.commit !== undefined ? { index_commit: from.commit } : {}),
    }

    const all = await listNow()
    const rows = all.flatMap((l) => (l.kind === 'installed' ? [{ installed: l.installed, manifest: l.manifest }] : []))
    wasm.plugin_install_check(manifestJson, sourceJson, hewVersion(), JSON.stringify(rows))
    checkCommandNames(manifest, rows)
    const existing = all.find((l) => (l.kind === 'installed' ? l.installed.id : l.id) === id)
    // A record from a newer Hew is refused; a folder with no record at
    // all is an install that never finished, and is replaced; a readable
    // record beside a manifest Hew refuses is updated over.
    if (existing?.kind === 'unreadable' && !incomplete.has(id) && !refusedManifest.has(id)) {
      throw unreadableError(id, existing.reason)
    }
    const previous = existing?.kind === 'installed' ? existing.installed : (refusedManifest.get(id) ?? null)
    const previousManifest = existing?.kind === 'installed' ? existing.manifest : null

    const consent = JSON.parse(
      wasm.plugin_consent(
        manifestJson,
        sourceJson,
        previous === null ? undefined : JSON.stringify(previous),
        previousManifest === null ? undefined : JSON.stringify(previousManifest),
        undefined,
        consentCatalogs(manifest, files),
      ),
    ) as ConsentPayload
    // The sheet says where it came from as the row will: a folder copy is
    // told apart by `origin`, which the kernel's payload does not carry.
    if (fromFolder) consent.source = source

    const plugins = await pluginsDir(false)
    if (plugins !== null) await clearStaging(plugins, id)
    // One waiting install per plugin: a newer one replaces the older, and
    // this tab's sheets hear of it.
    let replaced = false
    for (const [t, other] of pendings) if (other.id === id) replaced = pendings.delete(t)
    const token = newToken()
    pendings.set(token, {
      id,
      files,
      source,
      consent,
      manifest,
      previous,
      previousJson: previous === null ? null : comparable(previous),
      createdAt: now(),
      origin,
    })
    if (replaced) listeners.forEach((l) => l())
    return { token, consent }
  }

  const expired = (p: Pending, at: number): boolean => p.held !== true && at - p.createdAt > PENDING_TTL_MS

  /** What is installed under a pending install's id, as `list` answers now. */
  async function replacing(p: Pending) {
    const all = await listNow()
    const rows = all.flatMap((l) => (l.kind === 'installed' ? [{ installed: l.installed, manifest: l.manifest }] : []))
    const row = all.find((l) => (l.kind === 'installed' ? l.installed.id : l.id) === p.id)
    const unreadable = row?.kind === 'unreadable' && !incomplete.has(p.id) && !refusedManifest.has(p.id) ? row.reason : null
    const record = row?.kind === 'installed' ? row.installed : refusedManifest.get(p.id)
    const json = record === undefined ? null : comparable(record)
    return { rows, unreadable, json }
  }

  return {
    holdPending: (token) =>
      reading(async () => {
        const p = pendings.get(token)
        if (p === undefined || expired(p, now())) return false
        const nowIs = await replacing(p)
        p.held = nowIs.unreadable === null && nowIs.json === p.previousJson
        return p.held
      }),

    async stageIndex(id, version) {
      const list = listSource(deps)
      // What to fetch is decided under the lock; the download is not made
      // under it, so other changes need not wait for the network.
      const target = await reading(async () => {
        if (list.off()) throw notOnList()
        const cached = await readCachedList(await opfsRoot())
        if (cached === null) throw notOnList()
        const wasm = await deps.wasm()
        if (wasm.plugin_list_stage === undefined) {
          throw new PluginError('unsupported', 'This build of Hew cannot read the plugin list.', { what: 'list' })
        }
        const installed = JSON.stringify(installedStates(await listNow()))
        return JSON.parse(wasm.plugin_list_stage(cached.text, installed, hewVersion(), id, version)) as StageTarget
      })
      let bytes: Uint8Array
      try {
        let url: string
        try {
          url = listedFileUrl(target.source, target.package, target.commit)
        } catch {
          throw entryMismatch()
        }
        bytes = await list.fetcher.fetchBytes(url, target.bytes)
      } catch (e) {
        if (e instanceof PluginError) throw e
        if (e instanceof RemoteFetchError) {
          if (e.code === 'too_large') throw hashMismatch()
          if (e.code === 'http_status' && (e.status === 404 || e.status === 410)) throw notOnList()
        }
        throw fetchRefusal(e)
      }
      if (bytes.length !== target.bytes || (await sha256Hex(bytes)) !== target.sha256) throw hashMismatch()
      return serial(() =>
        stagePackage(bytes, {
          kind: 'index',
          id: target.id,
          url: target.source,
          version: target.version,
          // A web source has no commit to pin.
          commit: target.source.startsWith('web:') ? undefined : target.commit,
        }),
      )
    },

    announce: notify,

    setBlocked: (id, blocked) =>
      serial(async () => {
        checkedId(id)
        const plugins = await pluginsDir(false)
        const folder = plugins === null ? null : await subdir(plugins, id, false)
        const bytes = folder === null ? null : await readOptional(folder, INSTALLED_FILE)
        if (folder === null || bytes === null) throw notInstalled(id)
        // Only the record is read, so a plugin whose manifest this Hew
        // refuses is blocked too; a newer Hew's record is never rewritten.
        try {
          parseRecord(id, bytes)
        } catch (e) {
          if (e instanceof Unreadable) throw unreadableError(id, e.message)
          throw e
        }
        const record = JSON.parse(decoder.decode(bytes)) as Installed
        if (blocked === null ? record.blocked === undefined : sameJson(record.blocked, blocked)) return false
        if (blocked === null) delete record.blocked
        else record.blocked = blocked
        await writeFileIn(folder, INSTALLED_FILE, recordBytes(record))
        notify()
        return true
      }),

    list: () =>
      reading(async (recovered) => {
        const rows = await listWithBlocks()
        if (recovered) await sweep()
        return rows
      }),

    stageFile: (file) =>
      serial(async () => {
        if (!file.name.toLowerCase().endsWith('.hewplugin')) {
          throw new PluginError('package_unreadable', 'This file is not a plugin package. Plugin packages end in .hewplugin.', { why: 'not_hewplugin' })
        }
        if (file.size > MAX_PACKAGE_BYTES) {
          throw new PluginError('package_too_large', 'This package is too large.', PACKAGE_LIMITS)
        }
        return stagePackage(new Uint8Array(await file.arrayBuffer()), { kind: 'file', name: file.name })
      }),

    stageFolder: (dir) =>
      serial(async () => {
        const bytes = await packFolder(dir)
        return stagePackage(bytes, { kind: 'folder', name: folderSourceName(dir) })
      }),

    commit: (token, accept) =>
      serial(async () => {
        const p = pendings.get(token)
        if (p === undefined) {
          throw new PluginError('pending_unknown', 'This install is no longer waiting for an answer. Start it again.')
        }
        pendings.delete(token)
        if (!accept) return null
        const at = now()
        if (expired(p, at)) {
          throw new PluginError('pending_expired', 'This install waited too long for an answer. Start it again.')
        }
        // What was installed may have changed since the sheet was shown: the
        // same checks run again, before anything is written.
        const wasm = await deps.wasm()
        const { rows, unreadable, json: nowJson } = await replacing(p)
        wasm.plugin_install_check(JSON.stringify(p.manifest), JSON.stringify(p.source), hewVersion(), JSON.stringify(rows))
        checkCommandNames(p.manifest, rows)
        if (unreadable !== null) throw unreadableError(p.id, unreadable)
        if (nowJson !== p.previousJson) {
          throw new PluginError('pending_stale', 'This plugin changed while the install was waiting. Start the install again.')
        }
        const manifestBytes = p.files.get(MANIFEST_FILE)
        if (manifestBytes === undefined) throw new PluginError('manifest_missing', 'The package has no hew-plugin.json at its top level.')
        const plugins = (await pluginsDir(true)) as FileSystemDirectoryHandle
        const staging = await mkdir(plugins, STAGING)
        const name = `${p.id}-${token}`
        await removeIn(staging, name)
        const fresh = await mkdir(staging, name)
        const record = recordFor(p, at)
        await writeFileIn(fresh, MANIFEST_FILE, manifestBytes)
        const filesDir = await mkdir(fresh, FILES)
        for (const [rel, bytes] of p.files) await writeNested(filesDir, rel, bytes)
        await writeFileIn(fresh, INSTALLED_FILE, recordBytes(record))

        // The installed version becomes the new one's `previous/`; its own
        // `previous/` is dropped. Saved data belongs to the id, so it comes
        // along. Everything is ready in staging before the installed folder
        // is touched.
        const current = await subdir(plugins, p.id, false)
        if (current !== null) {
          await putStorage(fresh, await readOptional(current, STORAGE_FILE))
          if (nowJson !== null) await copyTree(current, await mkdir(fresh, PREVIOUS), { skip: PREVIOUS, last: INSTALLED_FILE })
        }
        try {
          await swapIn(plugins, staging, p.id, fresh, token)
        } catch (e) {
          await removeIn(staging, name).catch(() => undefined)
          throw e
        }
        await removeIn(staging, name).catch(() => undefined)
        notify()
        return record
      }),

    setEnabled: (id, enabled, shown) =>
      serial(async () => {
        const { installed, manifest } = await installedNow(id)
        if (enabled && shown !== undefined && recordFingerprint(installed) !== shown) throw pluginChanged()
        const block = enabled ? blockOf(installed) : null
        if (block !== null) throw blockedError(block.reason)
        if (enabled && !installed.enabled) await checkCanEnable(manifest, installed.source)
        installed.enabled = enabled
        if (enabled) installed.startup_allowed = true
        await writeRecord(installed)
        const also = enabled ? [] : await turnOffDependents(id)
        notify()
        return also
      }),

    uninstall: (id, shown) =>
      serial(async () => {
        checkedId(id)
        const plugins = await pluginsDir(false)
        // Gone already: there is nothing left to do.
        if (plugins === null || (await subdir(plugins, id, false)) === null) return
        if (shown !== undefined && enabledDependents(await readable(), id).some((d) => !shown.includes(d))) throw pluginChanged()
        await turnOffDependents(id)
        await purge(id)
        notify()
      }),

    previous: (id) =>
      reading(async () => {
        await installedNow(id)
        const plugins = (await pluginsDir(false)) as FileSystemDirectoryHandle
        const current = (await subdir(plugins, id, false)) as FileSystemDirectoryHandle
        const previous = await subdir(current, PREVIOUS, false)
        if (previous === null) throw new PluginError('no_previous_version', `"${id}" has no earlier version to go back to.`, { id })
        try {
          return await readIn(previous, id)
        } catch (e) {
          if (e instanceof Unreadable) throw unreadableError(id, e.message)
          throw e
        }
      }),

    rollback: (id, shown) =>
      serial(async () => {
        const cur = await installedNow(id)
        const plugins = (await pluginsDir(false)) as FileSystemDirectoryHandle
        const current = (await subdir(plugins, id, false)) as FileSystemDirectoryHandle
        const previous = await subdir(current, PREVIOUS, false)
        if (previous === null) throw new PluginError('no_previous_version', `"${id}" has no earlier version to go back to.`, { id })
        let before: Installed
        let beforeManifest: PluginManifest
        try {
          const read = await readIn(previous, id)
          before = read.installed
          beforeManifest = read.manifest
        } catch (e) {
          if (e instanceof Unreadable) throw unreadableError(id, e.message)
          throw e
        }
        // What was shown is what comes back, or nothing does.
        if (shown !== undefined && rollbackFingerprint(cur.installed, before) !== shown) throw pluginChanged()
        const list = await readCachedList(await opfsRoot())
        const blocked = list === null || isDeveloperFolder(before.source) ? null : blockFor(list, id, before.version)
        if (blocked !== null) throw blockedError(blocked.reason)
        // The version coming back follows the install rules, checked
        // against what is installed now, before anything moves: its Hew
        // version and what it requires, and no command name another plugin
        // has.
        {
          const wasm = await deps.wasm()
          const rows = (await listNow()).flatMap((l) => (l.kind === 'installed' ? [{ installed: l.installed, manifest: l.manifest }] : []))
          wasm.plugin_install_check(JSON.stringify(beforeManifest), JSON.stringify(before.source), hewVersion(), JSON.stringify(rows))
          checkCommandNames(beforeManifest, rows)
        }
        // The earlier version becomes the plugin; the one being replaced
        // becomes its `previous/`, so a second rollback goes forward again.
        // The new arrangement is built whole in staging first; saved data
        // stays the plugin's, so the version coming back gets the current
        // copy, not the one it had when it was replaced.
        const staging = await mkdir(plugins, STAGING)
        const token = newToken()
        const name = `${id}-${token}`
        try {
          await removeIn(staging, name)
          const swap = await mkdir(staging, name)
          await copyTree(previous, swap, { last: INSTALLED_FILE })
          // A block it carried when it was replaced does not come back with
          // it; the next apply of the list decides.
          const returning = JSON.parse(decoder.decode(await readFileIn(swap, INSTALLED_FILE))) as Installed
          let changed = returning.blocked !== undefined
          delete returning.blocked
          // Going up is an update, which leaves the plugin on or off as it
          // is; going back restores what the earlier record says.
          if (compareVersions(returning.version, cur.installed.version) > 0 && returning.enabled !== cur.installed.enabled) {
            returning.enabled = cur.installed.enabled
            changed = true
          }
          if (changed) await writeFileIn(swap, INSTALLED_FILE, recordBytes(returning))
          await putStorage(swap, await readOptional(current, STORAGE_FILE))
          await copyTree(current, await mkdir(swap, PREVIOUS), { skip: PREVIOUS, last: INSTALLED_FILE })
          await swapIn(plugins, staging, id, swap, token)
        } catch (e) {
          await removeIn(staging, name).catch(() => undefined)
          throw e
        }
        await removeIn(staging, name).catch(() => undefined)
        notify()
        return (await installedNow(id)).installed
      }),

    setGrant: (id, grant, optional) =>
      serial(async () => {
        const plugins = (await pluginsDir(false)) as FileSystemDirectoryHandle | null
        const { installed, manifest } = await installedNow(id)
        const block = blockOf(installed)
        if (block !== null) throw blockedError(block.reason)
        const names = (list: unknown, declared: readonly string[] | undefined): string[] => {
          if (!Array.isArray(list) || list.some((n) => typeof n !== 'string')) {
            throw new PluginError('unknown_permission', 'A permission must be named as the plugin declares it.')
          }
          const out = [...new Set(list as string[])]
          const bad = out.find((n) => !(declared ?? []).includes(n))
          if (bad !== undefined) {
            throw new PluginError('unknown_permission', 'This plugin does not declare one of the permissions asked for.')
          }
          return out
        }
        const nextGrant = names(grant, manifest.permissions)
        const nextOptional = names(optional, manifest.optionalPermissions)
        const folder = await subdir(plugins as FileSystemDirectoryHandle, id, false)
        if (folder === null) throw notInstalled(id)
        installed.grant = nextGrant
        installed.optional_granted = nextOptional
        await writeFileIn(folder, INSTALLED_FILE, recordBytes(installed))
        const stored = (await installedNow(id)).installed
        notify()
        return stored
      }),

    grantLines: (id, grant, optional) =>
      reading(async () => {
        const { installed, manifest } = await installedNow(id)
        const wasm = await deps.wasm()
        if (typeof wasm.plugin_grant_lines !== 'function') {
          throw new PluginError('unsupported', 'This build of Hew cannot say what a permission would allow.', { what: 'permission' })
        }
        let parsed: unknown
        try {
          parsed = JSON.parse(wasm.plugin_grant_lines(JSON.stringify(manifest), JSON.stringify(installed), JSON.stringify(grant), JSON.stringify(optional)))
        } catch (e) {
          throw toPluginError(e)
        }
        const r = (typeof parsed === 'object' && parsed !== null ? parsed : {}) as { added?: unknown; warnings?: unknown }
        const lines = (Array.isArray(r.added) ? r.added : []).flatMap((l): PermissionLine[] =>
          typeof l === 'object' && l !== null && typeof (l as PermissionLine).name === 'string' && typeof (l as PermissionLine).text === 'string'
            ? [{ name: (l as PermissionLine).name, text: cleanText((l as PermissionLine).text, 200) }]
            : [],
        )
        const warnings = (Array.isArray(r.warnings) ? r.warnings : []).flatMap((w) => (typeof w === 'string' ? [cleanText(w, 300)] : []))
        return { added: lines, warnings }
      }),

    readFile: (id, rel, maxBytes) =>
      reading(async () => {
        const segments = checkedRel(rel)
        await installedNow(id)
        const plugins = (await pluginsDir(false)) as FileSystemDirectoryHandle
        let at = (await subdir(plugins, id, false)) as FileSystemDirectoryHandle
        for (const s of [FILES, ...segments.slice(0, -1)]) {
          const next = await subdir(at, s, false)
          if (next === null) throw new PluginError('package_path_invalid', `The package holds "${rel}", which is not a file name Hew accepts.`, { path: rel })
          at = next
        }
        const name = segments[segments.length - 1]
        let size = 0
        try {
          if (maxBytes !== undefined) size = (await (await at.getFileHandle(name)).getFile()).size
          if (maxBytes === undefined || size <= maxBytes) return await readFileIn(at, name)
        } catch {
          throw new PluginError('package_path_invalid', `The package holds "${rel}", which is not a file name Hew accepts.`, { path: rel })
        }
        throw new PluginError('package_too_large', `"${rel}" is larger than ${maxBytes} bytes.`)
      }),

    storage: storageApi,

    onChanged(fn) {
      listeners.add(fn)
      return () => {
        listeners.delete(fn)
      }
    },
  }
}

interface StorageCtx {
  root: () => Promise<FileSystemDirectoryHandle>
  /** Plugin storage posts `{kind:'storage', id, keys}`; per-document storage
   *  adds `scope: 'document'` and `document_id`. */
  post: (
    message: { kind: 'storage'; id: string; keys: string[] } | { kind: 'storage'; id: string; scope: 'document'; document_id: string; keys: string[] },
  ) => void
  /** Runs a change under the plugin lock. */
  write: <T>(fn: () => Promise<T>) => Promise<T>
  /** Runs a read, under the lock where there is one. */
  read: <T>(fn: () => Promise<T>) => Promise<T>
}

type SavedData = Record<string, string>

const hasOwn = (o: object, k: string): boolean => Object.prototype.hasOwnProperty.call(o, k)

function makeStorage(ctx: StorageCtx): WebPluginStorage {
  const encode = new TextEncoder()

  const loneSurrogate = (text: string): boolean =>
    /[\uD800-\uDBFF](?![\uDC00-\uDFFF])|(?<![\uD800-\uDBFF])[\uDC00-\uDFFF]/.test(text)

  const checkedKey = (key: string): void => {
    // Text with a lone surrogate has no UTF-8 form: the desktop never
    // receives such a key, so neither store keeps one.
    if (typeof key !== 'string' || loneSurrogate(key)) {
      throw new PluginError('storage_key_invalid', `A storage key must be text, 1 to ${MAX_STORAGE_KEY_BYTES} bytes long.`)
    }
    const n = encode.encode(key).length
    if (n === 0 || n > MAX_STORAGE_KEY_BYTES) {
      throw new PluginError('storage_key_invalid', `A storage key must be 1 to ${MAX_STORAGE_KEY_BYTES} bytes long.`)
    }
  }
  /** A value is held to the same rule as a key: the desktop cannot take one
   *  with a lone surrogate (its JSON read of the call fails), and one saved
   *  here could never be read back there. */
  const checkedValue = (value: string): void => {
    if (typeof value !== 'string' || loneSurrogate(value)) {
      throw new PluginError('storage_value_invalid', 'A saved value must be text Hew can store: no unpaired surrogate characters.')
    }
  }
  const checkedDoc = (doc: string): void => {
    if (!validDocumentId(doc)) throw new PluginError('document_id_invalid', 'That is not a document id Hew uses.')
  }
  const treeQuota = (): PluginError =>
    new PluginError(
      'storage_quota',
      `This plugin's saved data would pass ${MAX_PLUGIN_DATA_BYTES >> 20} MB in all, the most a plugin may keep.`,
      { limit_mb: MAX_PLUGIN_DATA_BYTES >> 20 },
    )
  const quota = (): PluginError =>
    new PluginError('storage_quota', `This plugin's saved data would pass ${MAX_STORAGE_BYTES >> 20} MB, the most a plugin may keep.`, { limit_mb: MAX_STORAGE_BYTES >> 20 })
  const ioFailed = (): PluginError =>
    new PluginError('io', "Hew could not write this plugin's saved data. The disk or browser storage may be full or unavailable.", { what: 'saved_data' })
  const unreadable = (): PluginError =>
    new PluginError('storage_unreadable', "Hew cannot read this plugin's saved data; it is left as it is.")

  /** `plugins/<id>`, only when it holds a record: no call creates it. */
  async function folderOf(id: string): Promise<FileSystemDirectoryHandle> {
    checkedId(id)
    const plugins = await subdir(await ctx.root(), PLUGINS_DIR, false)
    const folder = plugins === null ? null : await subdir(plugins, id, false)
    if (folder === null || !(await hasFile(folder, INSTALLED_FILE))) throw notInstalled(id)
    return folder
  }

  async function load(folder: FileSystemDirectoryHandle, name = STORAGE_FILE): Promise<SavedData> {
    const bytes = await readOptional(folder, name)
    if (bytes === null) return {}
    if (bytes.length > MAX_STORAGE_BYTES) throw unreadable()
    let value: unknown
    try {
      value = JSON.parse(decoder.decode(bytes))
    } catch {
      throw unreadable()
    }
    if (typeof value !== 'object' || value === null || Array.isArray(value)) throw unreadable()
    if (!Object.values(value).every((v) => typeof v === 'string')) throw unreadable()
    // No prototype, so a key named `__proto__` is just a key.
    return Object.assign(Object.create(null) as SavedData, value)
  }

  /** Compact JSON with sorted keys, as the desktop file is written. */
  const dump = (data: SavedData): Uint8Array =>
    encode.encode(JSON.stringify(Object.fromEntries(Object.entries(data).sort(([a], [b]) => compareCodePoints(a, b)))))

  /** `plugin-data/<id>/` (made when `create`), or null when it is not there. */
  async function treeOf(id: string, create: boolean): Promise<FileSystemDirectoryHandle | null> {
    const data = await subdir(await ctx.root(), DATA_DIR, create)
    return data === null ? null : subdir(data, id, create)
  }

  /** The size of file `name` in `dir`, or null when there is none. */
  async function sizeOf(dir: FileSystemDirectoryHandle, name: string): Promise<number | null> {
    let handle: FileSystemFileHandle
    try {
      handle = await dir.getFileHandle(name)
    } catch (e) {
      if (isNotFound(e)) return null
      throw unreadable()
    }
    return (await handle.getFile()).size
  }

  const cost = (size: number | null): number => (size === null ? 0 : Math.max(size, MIN_FILE_COST))

  /** What the tree holds, by walking it: every file at `cost`, the running
   *  total's own file left out. Infinity past the most entries it could hold. */
  async function measure(tree: FileSystemDirectoryHandle): Promise<number> {
    let total = 0
    let seen = 0
    const walk = async (dir: FileSystemDirectoryHandle, top: boolean): Promise<boolean> => {
      for await (const [name, handle] of dir.entries()) {
        if (++seen > MAX_TREE_ENTRIES) return false
        if (top && name === USAGE_FILE) continue
        if (handle.kind === 'directory') {
          if (!(await walk(handle as FileSystemDirectoryHandle, false))) return false
        } else {
          total += cost((await (handle as FileSystemFileHandle).getFile()).size)
        }
      }
      return true
    }
    return (await walk(tree, true)) ? total : Infinity
  }

  async function readTally(tree: FileSystemDirectoryHandle): Promise<number | null> {
    try {
      const bytes = await readOptional(tree, USAGE_FILE)
      if (bytes === null || bytes.length > 256) return null
      const value = (JSON.parse(decoder.decode(bytes)) as { bytes?: unknown } | null)?.bytes
      return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : null
    } catch {
      return null
    }
  }

  const writeTally = (tree: FileSystemDirectoryHandle, total: number): Promise<void> =>
    writeFileIn(tree, USAGE_FILE, encode.encode(JSON.stringify({ bytes: total })))

  /** Runs `write`, which turns files counting `before` toward the tree's
   *  quota into files counting `after`, as the desktop store does: the total
   *  in `usage.json` is raised before the write to cover both and lowered
   *  after it, so a write cut short leaves it too high, never too low; a
   *  missing total is measured; a growing write the total refuses is checked
   *  again against a walk before it is refused. A write that does not grow
   *  the tree is never refused. */
  async function charge(tree: FileSystemDirectoryHandle, before: number, after: number, write: () => Promise<void>): Promise<void> {
    const total = (await readTally(tree)) ?? (await measure(tree))
    let rest = Math.max(0, total - before)
    if (after > before && rest + after > MAX_PLUGIN_DATA_BYTES) {
      const exact = await measure(tree)
      rest = Math.max(0, exact - before)
      if (rest + after > MAX_PLUGIN_DATA_BYTES) {
        if (Number.isFinite(exact)) await writeTally(tree, exact).catch(() => undefined)
        throw treeQuota()
      }
    }
    await writeTally(tree, rest + before + after)
    await write()
    await writeTally(tree, rest + after).catch(() => undefined)
  }

  /** `plugin-data/<id>/documents/`, or null when it is not there. */
  async function documentsOf(id: string): Promise<FileSystemDirectoryHandle | null> {
    const tree = await treeOf(id, false)
    return tree === null ? null : subdir(tree, DOCUMENTS_DIR, false)
  }

  /** The checks every per-document call makes, in the desktop's order: the
   *  plugin id, the document id, the key, then that the plugin is installed. */
  async function docChecks(id: string, doc: string, key?: string): Promise<void> {
    checkedId(id)
    checkedDoc(doc)
    if (key !== undefined) checkedKey(key)
    await folderOf(id)
  }

  const wrap = <T>(fn: () => Promise<T>): Promise<T> =>
    fn().catch((e) => {
      throw toPluginError(e)
    })

  return {
    storageGet: (id, key) =>
      wrap(() =>
        ctx.read(async () => {
          checkedKey(key)
          const data = await load(await folderOf(id))
          return hasOwn(data, key) ? data[key] : null
        }),
      ),

    storageList: (id) =>
      wrap(() =>
        ctx.read(async () => Object.keys(await load(await folderOf(id))).sort(compareCodePoints)),
      ),

    storageSet: (id, key, value) =>
      wrap(() =>
        ctx.write(async () => {
          checkedKey(key)
          checkedValue(value)
          // Too large on its own: refused before the file is read.
          if (encode.encode(key).length + encode.encode(value).length > MAX_STORAGE_BYTES) throw quota()
          const folder = await folderOf(id)
          const data = await load(folder)
          data[key] = value
          const bytes = dump(data)
          if (bytes.length > MAX_STORAGE_BYTES) throw quota()
          await writeFileIn(folder, STORAGE_FILE, bytes)
          ctx.post({ kind: 'storage', id, keys: [key] })
        }),
      ),

    storageDelete: (id, key) =>
      wrap(() =>
        ctx.write(async () => {
          checkedKey(key)
          const folder = await folderOf(id)
          const data = await load(folder)
          if (!hasOwn(data, key)) return
          delete data[key]
          if (Object.keys(data).length === 0) await removeIn(folder, STORAGE_FILE)
          else await writeFileIn(folder, STORAGE_FILE, dump(data))
          ctx.post({ kind: 'storage', id, keys: [key] })
        }),
      ),

    docStorageGet: (id, doc, key) =>
      wrap(() =>
        ctx.read(async () => {
          await docChecks(id, doc, key)
          const docs = await documentsOf(id)
          if (docs === null) return null
          const data = await load(docs, `${doc}.json`)
          return hasOwn(data, key) ? data[key] : null
        }),
      ),

    docStorageList: (id, doc) =>
      wrap(() =>
        ctx.read(async () => {
          await docChecks(id, doc)
          const docs = await documentsOf(id)
          return docs === null ? [] : Object.keys(await load(docs, `${doc}.json`)).sort(compareCodePoints)
        }),
      ),

    docStorageSet: (id, doc, key, value) =>
      wrap(() =>
        ctx.write(async () => {
          checkedId(id)
          checkedDoc(doc)
          checkedKey(key)
          checkedValue(value)
          // Too large on its own: refused before anything is read or made.
          if (encode.encode(key).length + encode.encode(value).length > MAX_STORAGE_BYTES) throw quota()
          await folderOf(id)
          // `subdir` answers null for any failure (quota, I/O, a file where
          // a folder belongs): the desktop reports `io` for those, so does this.
          const tree = await treeOf(id, true)
          const docs = tree === null ? null : await subdir(tree, DOCUMENTS_DIR, true)
          if (tree === null || docs === null) throw ioFailed()
          const name = `${doc}.json`
          const before = await sizeOf(docs, name)
          const data = await load(docs, name)
          data[key] = value
          const bytes = dump(data)
          if (bytes.length > MAX_STORAGE_BYTES) throw quota()
          await charge(tree, cost(before), cost(bytes.length), () => writeFileIn(docs, name, bytes))
          ctx.post({ kind: 'storage', id, scope: 'document', document_id: doc, keys: [key] })
        }),
      ),

    docStorageDelete: (id, doc, key) =>
      wrap(() =>
        ctx.write(async () => {
          await docChecks(id, doc, key)
          const tree = await treeOf(id, false)
          const docs = tree === null ? null : await subdir(tree, DOCUMENTS_DIR, false)
          if (tree === null || docs === null) return
          const name = `${doc}.json`
          const before = await sizeOf(docs, name)
          const data = await load(docs, name)
          if (!hasOwn(data, key)) return
          delete data[key]
          if (Object.keys(data).length === 0) {
            await charge(tree, cost(before), 0, () => removeIn(docs, name))
          } else {
            const bytes = dump(data)
            await charge(tree, cost(before), cost(bytes.length), () => writeFileIn(docs, name, bytes))
          }
          ctx.post({ kind: 'storage', id, scope: 'document', document_id: doc, keys: [key] })
        }),
      ),
  }
}

let defaultStore: WebPluginStore | null = null

/** The localStorage key of one of a plugin's small settings, `rest`:
 *  `hew.plugin.<id>/<encoded rest>`. An id holds no `/`, so the id and the
 *  encoded rest cannot alias another plugin's keys, and purge removes every
 *  key under `hew.plugin.<id>/`. */
export function pluginKey(id: string, rest: string): string {
  return `${KEY_PREFIX}${id}/${encodeURIComponent(rest)}`
}

/** The store the module-level storage calls use: this tab's file system,
 *  the `hew-plugins` channel and `navigator.locks`. */
function defaultPluginStore(): WebPluginStore {
  if (defaultStore === null) {
    defaultStore = makeWebPluginStore({
      wasm: () => Promise.reject(new Error('the kernel is not used for saved data')),
    })
  }
  return defaultStore
}

/** The value saved under `key`, or null. */
export const storageGet = (id: string, key: string): Promise<string | null> => defaultPluginStore().storage.storageGet(id, key)
/** Saves `value` under `key`; other windows hear `{kind:'storage', id, keys}`. */
export const storageSet = (id: string, key: string, value: string): Promise<void> =>
  defaultPluginStore().storage.storageSet(id, key, value)
/** Removes `key`; a missing key is not an error and announces nothing. */
export const storageDelete = (id: string, key: string): Promise<void> => defaultPluginStore().storage.storageDelete(id, key)
/** Every saved key, sorted. */
export const storageList = (id: string): Promise<string[]> => defaultPluginStore().storage.storageList(id)
/** The value saved under `key` for one document, or null. */
export const docStorageGet = (id: string, docId: string, key: string): Promise<string | null> =>
  defaultPluginStore().storage.docStorageGet(id, docId, key)
/** Saves `value` under `key` for one document; other windows hear
 *  `{kind:'storage', id, scope:'document', document_id, keys}`. */
export const docStorageSet = (id: string, docId: string, key: string, value: string): Promise<void> =>
  defaultPluginStore().storage.docStorageSet(id, docId, key, value)
/** Removes `key` from one document's saved data; the file goes with its last key. */
export const docStorageDelete = (id: string, docId: string, key: string): Promise<void> =>
  defaultPluginStore().storage.docStorageDelete(id, docId, key)
/** Every key saved for one document, sorted. */
export const docStorageList = (id: string, docId: string): Promise<string[]> => defaultPluginStore().storage.docStorageList(id, docId)

/** Replaces a plugin's grant (`WebPluginStore.setGrant`) on this tab's
 *  store; for `storeAccess`'s `setGrant`. It does not ask: the caller does. */
export const setGrant = (id: string, grant: string[], optional: string[]): Promise<Installed> =>
  defaultPluginStore().setGrant(id, grant, optional)
