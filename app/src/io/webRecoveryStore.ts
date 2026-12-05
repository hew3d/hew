/**
 * WebRecoveryStore — browser implementation of RecoveryStore using IndexedDB.
 *
 * db: "hew-recovery", object store: "snapshot". One record PER TAB, keyed by a
 * per-tab id, mirroring the desktop store's per-window `recovery-<label>.hew`
 * files. IndexedDB is scoped per-ORIGIN, not per-tab, so a single shared key
 * would let a second tab's autosave silently clobber the first tab's
 * crash-recovery snapshot (audit q-web-robustness, critical) — per-tab keys
 * are what keep two open documents from destroying each other's safety net.
 *
 * The per-tab id lives in `sessionStorage`: unique per tab, stable across a
 * reload, and gone when the tab closes or crashes. A crashed tab therefore
 * leaves an ORPHANED slot that a freshly opened tab (with a new id) finds and
 * offers to recover — exactly the crash-recovery path. To avoid offering a
 * snapshot still owned by a LIVE sibling tab, `list()` pings every tab over a
 * BroadcastChannel and excludes the slots that answer.
 *
 * Failures: `write`, `writeSource` and `adopt` REJECT when nothing was
 * stored (no IndexedDB, blocked, out of space), because a swallowed write
 * leaves the user believing there is a recovery copy when there is none.
 * Everything else never throws: without IndexedDB, reads resolve empty and
 * clears are no-ops.
 *
 * Ownership: a page changes only the records it stored or adopted itself.
 * Whatever else sits under its tab id (left by an earlier page of the tab, or
 * written by a duplicate of the tab, which shares the id) is someone's
 * unrecovered work: the page takes a new id before its first write, and its
 * clears do nothing until then.
 *
 * A source stored ahead of its snapshot can be left without one (the snapshot
 * write ran out of space, or the page died in between). Nothing can recover
 * it, but until the page that stored it is gone its snapshot may still come.
 * Each such source names that page's Web Lock, held for as long as the page
 * lives, and `list()` removes the sources whose lock is free. A source with
 * no lock name (no Web Locks, or stored by an earlier release) is left alone.
 */

import { normalizeRecoveryMeta } from './recoveryStore'
import type { RecoveryListing, RecoveryMeta, RecoverySnapshot, RecoveryStore, RecoveryWriteOptions } from './recoveryStore'

const DB_NAME = 'hew-recovery'
const STORE_NAME = 'snapshot'
/** The `.skp` source of a snapshot's document is its own record in the same
 * store, keyed `<slot id>#src` — a separate record (not a field on the
 * snapshot) so the source, up to 100+ MB, is written only when it changes
 * rather than on every autosave, and so `list()` can skip it without
 * reading it. (No schema bump: the database stays at version 1.) */
const SOURCE_SUFFIX = '#src'
const sourceKey = (slot: string): string => slot + SOURCE_SUFFIX
/** The record naming the lock of the page that stored a slot's source, kept
 * only until the slot has a snapshot. */
const SOURCE_PAGE_SUFFIX = '#src-page'
const sourcePageKey = (slot: string): string => slot + SOURCE_PAGE_SUFFIX
const PAGE_LOCK_PREFIX = 'hew-recovery-page:'
const TAB_ID_KEY = 'hew.recovery.tab'
const PRESENCE_CHANNEL = 'hew-recovery-presence'
/** How long `list()` waits for live tabs to answer a presence ping. */
const PRESENCE_WINDOW_MS = 200

interface StoredRecord {
  bytes: Uint8Array
  meta: RecoveryMeta
}

function hasIndexedDB(): boolean {
  return typeof indexedDB !== 'undefined'
}

/** This tab's stable id. sessionStorage survives a reload but not a close, so
 * it is unique per tab and a closed/crashed tab's slot becomes orphaned. Falls
 * back to a module-scoped id if sessionStorage is unavailable (still unique
 * per page load, just not across a reload). */
let fallbackTabId: string | null = null
function tabId(): string {
  try {
    const existing = sessionStorage.getItem(TAB_ID_KEY)
    if (existing !== null && existing !== '') return existing
    const fresh = newId()
    sessionStorage.setItem(TAB_ID_KEY, fresh)
    return fresh
  } catch {
    if (fallbackTabId === null) fallbackTabId = newId()
    return fallbackTabId
  }
}

/** Give this tab a new slot id, leaving whatever is stored under the old one. */
function renewTabId(): void {
  const fresh = newId()
  try {
    sessionStorage.setItem(TAB_ID_KEY, fresh)
  } catch {
    fallbackTabId = fresh
  }
}

function webLocks(): LockManager | null {
  return typeof navigator !== 'undefined' && navigator.locks !== undefined ? navigator.locks : null
}

function newId(): string {
  try {
    return crypto.randomUUID()
  } catch {
    // Non-secure contexts without randomUUID: getRandomValues is still fine
    // for a non-security-sensitive slot id.
    const a = new Uint32Array(4)
    crypto.getRandomValues(a)
    return Array.from(a, (n) => n.toString(16)).join('')
  }
}

/** Open (creating if needed) the recovery database. */
function openDb(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const req = indexedDB.open(DB_NAME, 1)
    req.onupgradeneeded = () => {
      const db = req.result
      if (!db.objectStoreNames.contains(STORE_NAME)) {
        db.createObjectStore(STORE_NAME)
      }
    }
    req.onsuccess = () => resolve(req.result)
    req.onerror = () => reject(req.error ?? new Error('indexedDB.open failed'))
  })
}

/** Wrap an IDBRequest in a Promise. */
function requestToPromise<T>(req: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    req.onsuccess = () => resolve(req.result)
    req.onerror = () => reject(req.error ?? new Error('IDBRequest failed'))
  })
}

export class WebRecoveryStore implements RecoveryStore {
  /** Responds to other tabs' presence pings so this tab's live slot is never
   * offered to them for recovery. Null where BroadcastChannel is absent. */
  private readonly presence: BroadcastChannel | null
  /** True while what is stored under this tab's id was put there by this page
   * (see "Ownership" above). */
  private owns = false
  /** The slots the last `list()` offered: what `discardAll` removes. */
  private offered: string[] = []
  /** The name of the lock this page holds until it is gone, once asked for;
   * resolves null where there is no such lock to hold. */
  private pageLock: Promise<string | null> | null = null

  constructor() {
    let channel: BroadcastChannel | null = null
    try {
      if (typeof BroadcastChannel !== 'undefined') {
        channel = new BroadcastChannel(PRESENCE_CHANNEL)
        channel.addEventListener('message', (e: MessageEvent) => {
          const msg = e.data as { type?: string; nonce?: string } | null
          if (msg?.type === 'ping' && typeof msg.nonce === 'string') {
            channel?.postMessage({ type: 'alive', tabId: tabId(), nonce: msg.nonce })
          }
        })
      }
    } catch {
      channel = null
    }
    this.presence = channel
  }

  async write(bytes: Uint8Array, meta: RecoveryMeta, options?: RecoveryWriteOptions): Promise<void> {
    const record: StoredRecord = { bytes, meta }
    await this.readwrite(async (store) => {
      const own = await this.writingSlot(store)
      store.put(record, own)
      store.delete(sourcePageKey(own))
      if (options?.dropSource === true) store.delete(sourceKey(own))
    })
    this.owns = true
  }

  async writeSource(source: Uint8Array | null): Promise<void> {
    // Nothing of this page's to remove.
    if (source === null && !this.owns) return
    // Held before the source is stored, so no other page can find it unowned.
    const page = source === null ? null : await this.holdPageLock()
    await this.readwrite(async (store) => {
      const own = await this.writingSlot(store)
      if (source === null) {
        store.delete(sourceKey(own))
        store.delete(sourcePageKey(own))
        return
      }
      const snapshot = await requestToPromise<unknown>(store.get(own))
      store.put(source, sourceKey(own))
      if (snapshot === undefined && page !== null) store.put(page, sourcePageKey(own))
      else store.delete(sourcePageKey(own))
    })
    this.owns = true
  }

  private holdPageLock(): Promise<string | null> {
    this.pageLock ??= new Promise((resolve) => {
      const locks = webLocks()
      if (locks === null) {
        resolve(null)
        return
      }
      const name = PAGE_LOCK_PREFIX + newId()
      locks
        .request(name, () => {
          resolve(name)
          // Never settles: the browser releases the lock with the page.
          return new Promise<never>(() => {})
        })
        .catch(() => resolve(null))
    })
    return this.pageLock
  }

  /** The id this page may write under, taking a new one if the current one
   * holds records the page does not own. */
  private async writingSlot(store: IDBObjectStore): Promise<string> {
    if (this.owns) return tabId()
    const own = tabId()
    const [record, source] = await Promise.all([
      requestToPromise<unknown>(store.get(own)),
      requestToPromise<unknown>(store.get(sourceKey(own))),
    ])
    // An earlier first write of this page may have committed while this one
    // waited its turn: what is under the id is then this page's.
    if (this.owns) return tabId()
    if (record !== undefined || source !== undefined) renewTabId()
    return tabId()
  }

  /** Run `work` in one read-write transaction: all of it is stored, or the
   * returned promise rejects and none of it is. */
  private async readwrite(work: (store: IDBObjectStore) => void | Promise<void>): Promise<void> {
    if (!hasIndexedDB()) throw new Error('IndexedDB is unavailable')
    const db = await openDb()
    try {
      const tx = db.transaction(STORE_NAME, 'readwrite')
      const done = txDone(tx)
      await Promise.all([done, work(tx.objectStore(STORE_NAME))])
    } finally {
      db.close()
    }
  }

  async list(): Promise<RecoveryListing[]> {
    if (!hasIndexedDB()) return []
    try {
      await this.removeAbandonedSources()
    } catch {
      // Only tidying: what stays is looked at again next time.
    }
    let entries: { slot: string; meta: RecoveryMeta }[] = []
    try {
      const db = await openDb()
      try {
        const tx = db.transaction(STORE_NAME, 'readonly')
        const store = tx.objectStore(STORE_NAME)
        const keys = await requestToPromise<IDBValidKey[]>(store.getAllKeys())
        const records = await requestToPromise<StoredRecord[]>(store.getAll())
        entries = keys.flatMap((k, i) => {
          const key = String(k)
          const record = records[i]
          // Neither a source record nor the note of its page is a snapshot.
          if (key.endsWith(SOURCE_SUFFIX) || record?.meta === undefined) return []
          return [{ slot: key, meta: normalizeRecoveryMeta(record.meta) }]
        })
      } finally {
        db.close()
      }
    } catch {
      return []
    }
    // A reload keeps the tab id, so this tab can be offered the snapshot in
    // its own slot. Move to a new id, so that slot is an orphan like any
    // other and recovering it re-homes it.
    if (!this.owns && entries.some((e) => e.slot === tabId())) renewTabId()
    // Exclude slots owned by a currently-live tab (its own in-progress
    // document), so only orphaned (crashed/closed) snapshots are offered.
    const live = await this.liveTabs()
    const offered = entries
      .filter((e) => !live.has(e.slot))
      .sort((a, b) => b.meta.savedAt - a.meta.savedAt)
    this.offered = offered.map((e) => e.slot)
    return offered
  }

  /** Remove each source that has no snapshot and whose page is gone (see the
   * top of this file). */
  private async removeAbandonedSources(): Promise<void> {
    const locks = webLocks()
    if (locks === null) return
    const named: { slot: string; page: string }[] = []
    const db = await openDb()
    try {
      const store = db.transaction(STORE_NAME, 'readonly').objectStore(STORE_NAME)
      // Keys first, then the values of the note records alone: snapshots and
      // sources are never read here.
      const keys = await requestToPromise<IDBValidKey[]>(store.getAllKeys())
      const noteKeys = keys.filter((k) => String(k).endsWith(SOURCE_PAGE_SUFFIX))
      const pages = await Promise.all(noteKeys.map((k) => requestToPromise<unknown>(store.get(k))))
      noteKeys.forEach((k, i) => {
        const page = pages[i]
        if (typeof page !== 'string') return
        named.push({ slot: String(k).slice(0, -SOURCE_PAGE_SUFFIX.length), page })
      })
    } finally {
      db.close()
    }
    for (const { slot, page } of named) {
      await locks.request(page, { ifAvailable: true }, async (lock) => {
        if (lock === null) return
        await this.readwrite(async (store) => {
          // Looked at again inside the transaction that removes.
          const [snapshot, current] = await Promise.all([
            requestToPromise<unknown>(store.get(slot)),
            requestToPromise<unknown>(store.get(sourcePageKey(slot))),
          ])
          if (snapshot !== undefined || current !== page) return
          store.delete(sourceKey(slot))
          store.delete(sourcePageKey(slot))
        })
      })
    }
  }

  /** Ping every tab and collect the ids that answer within the window. */
  private liveTabs(): Promise<Set<string>> {
    const channel = this.presence
    if (channel === null) return Promise.resolve(new Set())
    return new Promise((resolve) => {
      const nonce = newId()
      const alive = new Set<string>()
      const onMessage = (e: MessageEvent) => {
        const msg = e.data as { type?: string; tabId?: string; nonce?: string } | null
        if (msg?.type === 'alive' && msg.nonce === nonce && typeof msg.tabId === 'string') {
          alive.add(msg.tabId)
        }
      }
      channel.addEventListener('message', onMessage)
      try {
        channel.postMessage({ type: 'ping', nonce })
      } catch {
        channel.removeEventListener('message', onMessage)
        resolve(alive)
        return
      }
      setTimeout(() => {
        channel.removeEventListener('message', onMessage)
        resolve(alive)
      }, PRESENCE_WINDOW_MS)
    })
  }

  async claim(slot: string): Promise<RecoverySnapshot | null> {
    if (!hasIndexedDB()) return null
    try {
      const db = await openDb()
      try {
        const store = db.transaction(STORE_NAME, 'readonly').objectStore(STORE_NAME)
        const [record, source] = await Promise.all([
          requestToPromise<StoredRecord | undefined>(store.get(slot)),
          requestToPromise<Uint8Array | undefined>(store.get(sourceKey(slot))),
        ])
        if (record == null) return null
        return { bytes: record.bytes, meta: normalizeRecoveryMeta(record.meta), source: source ?? null }
      } finally {
        db.close()
      }
    } catch {
      return null
    }
  }

  async adopt(slot: string): Promise<void> {
    if (this.owns && slot === tabId()) return
    let moved = false
    // One transaction: the copy exists under the old id or the new one at
    // every moment.
    await this.readwrite(async (store) => {
      const [record, source] = await Promise.all([
        requestToPromise<StoredRecord | undefined>(store.get(slot)),
        requestToPromise<Uint8Array | undefined>(store.get(sourceKey(slot))),
      ])
      if (record == null) return
      const own = await this.writingSlot(store)
      store.delete(slot)
      store.delete(sourceKey(slot))
      store.delete(sourcePageKey(slot))
      store.delete(sourcePageKey(own))
      store.put(record, own)
      if (source === undefined) store.delete(sourceKey(own))
      else store.put(source, sourceKey(own))
      moved = true
    })
    if (moved) this.owns = true
  }

  async clear(): Promise<void> {
    if (!this.owns) return
    try {
      await this.remove([tabId()])
      this.owns = false
    } catch {
      // Best-effort — never throw.
    }
  }

  async discardAll(): Promise<void> {
    try {
      await this.remove(this.offered)
      this.offered = []
    } catch {
      // Best-effort — never throw.
    }
  }

  /** Remove the snapshots in `slots`, with their sources. */
  private remove(slots: string[]): Promise<void> {
    return this.readwrite((store) => {
      for (const slot of slots) {
        store.delete(slot)
        store.delete(sourceKey(slot))
        store.delete(sourcePageKey(slot))
      }
    })
  }
}

function txDone(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve()
    tx.onerror = () => reject(tx.error ?? new Error('transaction failed'))
    // Running out of space aborts the transaction without an error event.
    tx.onabort = () => reject(tx.error ?? new Error('transaction aborted'))
  })
}
