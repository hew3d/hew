// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { makeIdbFake, type IdbFake } from '../test/idbFake'
import { fakeLocks } from '../test/locksFake'
import type { RecoveryMeta } from './recoveryStore'
import { WebRecoveryStore } from './webRecoveryStore'

const meta = (savedAt: number): RecoveryMeta => ({
  version: 1,
  savedAt,
  name: 'house',
  path: null,
  format: 'hew',
})

const bytes = (n: number) => new Uint8Array([n])

/** A lock manager nobody holds anything in: every earlier page is gone. */
const freshLocks = () => vi.stubGlobal('navigator', { locks: fakeLocks() })

let idb: IdbFake

beforeEach(() => {
  idb = makeIdbFake()
  vi.stubGlobal('indexedDB', idb.factory)
  freshLocks()
  // No sibling tabs: `list()` resolves without a presence window.
  vi.stubGlobal('BroadcastChannel', undefined)
  sessionStorage.setItem('hew.recovery.tab', 'this-tab')
})

afterEach(() => {
  vi.unstubAllGlobals()
  sessionStorage.clear()
})

/** A snapshot left behind by a tab that is gone. */
function orphan(savedAt = 1): void {
  idb.records.set('gone-tab', { bytes: bytes(7), meta: meta(savedAt) })
  idb.records.set('gone-tab#src', bytes(8))
}

describe('WebRecoveryStore: a failed write is reported', () => {
  it('rejects when the browser is out of storage, keeping the last good copy', async () => {
    const store = new WebRecoveryStore()
    await store.write(bytes(1), meta(1))
    idb.quotaExceeded = () => true
    await expect(store.write(bytes(2), meta(2))).rejects.toThrow()
    expect(idb.records.get('this-tab')).toMatchObject({ bytes: bytes(1) })
  })

  it('rejects when the database cannot be opened', async () => {
    idb.blocked = true
    await expect(new WebRecoveryStore().write(bytes(1), meta(1))).rejects.toThrow()
  })

  it('rejects when there is no IndexedDB at all', async () => {
    vi.stubGlobal('indexedDB', undefined)
    await expect(new WebRecoveryStore().write(bytes(1), meta(1))).rejects.toThrow()
  })

  it('rejects when the .skp source cannot be written', async () => {
    idb.quotaExceeded = () => true
    await expect(new WebRecoveryStore().writeSource(bytes(3))).rejects.toThrow()
  })
})

describe('WebRecoveryStore: the stored copy outlives a failed recovery', () => {
  it('claim reads the snapshot without removing it', async () => {
    orphan()
    const store = new WebRecoveryStore()
    const snapshot = await store.claim('gone-tab')
    expect(snapshot?.bytes).toEqual(bytes(7))
    expect(snapshot?.source).toEqual(bytes(8))
    expect(idb.records.get('gone-tab')).toMatchObject({ bytes: bytes(7) })
    expect(idb.records.get('gone-tab#src')).toEqual(bytes(8))
  })

  it("an offered snapshot in this tab's own slot survives this tab's next write", async () => {
    // A reload keeps the tab id, so the tab is offered its own snapshot.
    idb.records.set('this-tab', { bytes: bytes(7), meta: meta(1) })
    const store = new WebRecoveryStore()
    expect((await store.list()).map((l) => l.slot)).toEqual(['this-tab'])
    await store.write(bytes(2), meta(2))
    await store.clear()
    expect(idb.records.get('this-tab')).toMatchObject({ bytes: bytes(7) })
  })

  it('adopt moves the snapshot and its source to this tab', async () => {
    orphan()
    const store = new WebRecoveryStore()
    await store.adopt('gone-tab')
    expect([...idb.records.keys()].sort()).toEqual(['this-tab', 'this-tab#src'])
    expect(idb.records.get('this-tab')).toMatchObject({ bytes: bytes(7) })
  })

  it('an adopt that fails leaves the snapshot where it was', async () => {
    orphan()
    idb.quotaExceeded = () => true
    await expect(new WebRecoveryStore().adopt('gone-tab')).rejects.toThrow()
    expect([...idb.records.keys()].sort()).toEqual(['gone-tab', 'gone-tab#src'])
  })

  it("recovering this tab's own snapshot moves it under the tab's new id", async () => {
    idb.records.set('this-tab', { bytes: bytes(7), meta: meta(1) })
    const store = new WebRecoveryStore()
    await store.list()
    await store.adopt('this-tab')
    expect([...idb.records.keys()]).toEqual([sessionStorage.getItem('hew.recovery.tab')])
    expect(idb.records.has('this-tab')).toBe(false)
  })

  it('listing after this tab has autosaved keeps its slot id', async () => {
    const store = new WebRecoveryStore()
    await store.write(bytes(1), meta(1))
    await store.list()
    expect(sessionStorage.getItem('hew.recovery.tab')).toBe('this-tab')
  })
})

describe('WebRecoveryStore: only a copy this tab wrote or adopted is its to change', () => {
  /** What an earlier page under this tab id left behind; never listed here. */
  function leftBehind(): void {
    idb.records.set('this-tab', { bytes: bytes(7), meta: meta(1) })
    idb.records.set('this-tab#src', bytes(8))
  }
  const intact = () => [...idb.records.values()].some((v) => (v as { bytes?: Uint8Array }).bytes?.[0] === 7)
  const sources = () => [...idb.records.entries()].filter(([k]) => k.endsWith('#src')).map(([, v]) => (v as Uint8Array)[0])

  it('writes and clears of a page that never listed leave it alone', async () => {
    leftBehind()
    const store = new WebRecoveryStore()
    await store.clear()
    expect(intact()).toBe(true)
    await store.writeSource(null)
    expect(sources()).toEqual([8])
    await store.write(bytes(2), meta(2))
    await store.clear()
    expect(intact()).toBe(true)
    expect(sources()).toEqual([8])
  })

  it('adopting another copy does not overwrite it', async () => {
    leftBehind()
    idb.records.set('gone-tab', { bytes: bytes(5), meta: meta(1) })
    await new WebRecoveryStore().adopt('gone-tab')
    expect(intact()).toBe(true)
    expect(sources()).toEqual([8])
  })

  it('after clearing, a copy that appears under the id is not overwritten', async () => {
    // A duplicated tab shares the id.
    const store = new WebRecoveryStore()
    await store.write(bytes(1), meta(1))
    await store.clear()
    leftBehind()
    await store.write(bytes(2), meta(2))
    expect(intact()).toBe(true)
  })

  it('Discard removes the copies that were offered and no others', async () => {
    orphan()
    const store = new WebRecoveryStore()
    await store.list()
    idb.records.set('sibling', { bytes: bytes(5), meta: meta(3) })
    await store.discardAll()
    expect([...idb.records.keys()]).toEqual(['sibling'])
  })

  it('drops the old source only together with storing the snapshot', async () => {
    const store = new WebRecoveryStore()
    await store.writeSource(bytes(3))
    await store.write(bytes(1), meta(1))
    idb.quotaExceeded = () => true
    await expect(store.write(bytes(2), meta(2), { dropSource: true })).rejects.toThrow()
    expect(sources()).toEqual([3])
    idb.quotaExceeded = null
    await store.write(bytes(2), meta(2), { dropSource: true })
    expect(sources()).toEqual([])
  })
})

describe('WebRecoveryStore: first writes that overlap', () => {
  const TAB = () => sessionStorage.getItem('hew.recovery.tab')

  it('go to one slot, which clear then empties', async () => {
    const store = new WebRecoveryStore()
    await Promise.all([store.write(bytes(1), meta(1)), store.write(bytes(2), meta(2))])
    expect([...idb.records.keys()]).toEqual([TAB()])
    expect(idb.records.get(TAB()!)).toMatchObject({ bytes: bytes(2) })
    await store.clear()
    expect([...idb.records.keys()]).toEqual([])
  })

  it('move once, together, away from a copy that is not theirs', async () => {
    idb.records.set('this-tab', { bytes: bytes(7), meta: meta(1) })
    const store = new WebRecoveryStore()
    await Promise.all([store.write(bytes(1), meta(2)), store.write(bytes(2), meta(3))])
    await store.clear()
    expect([...idb.records.keys()]).toEqual(['this-tab'])
    expect(idb.records.get('this-tab')).toMatchObject({ bytes: bytes(7) })
  })

  it('keep a source beside its snapshot', async () => {
    const store = new WebRecoveryStore()
    await Promise.all([store.writeSource(bytes(3)), store.write(bytes(1), meta(1))])
    expect(idb.records.get(`${TAB()}#src`)).toEqual(bytes(3))
    await store.clear()
    expect([...idb.records.keys()]).toEqual([])
  })

  it('still move away from the other copy when the first of them fails', async () => {
    idb.records.set('this-tab', { bytes: bytes(7), meta: meta(1) })
    let puts = 0
    idb.quotaExceeded = () => (puts += 1) === 1
    const store = new WebRecoveryStore()
    const [first, second] = await Promise.allSettled([store.write(bytes(1), meta(2)), store.write(bytes(2), meta(3))])
    expect([first.status, second.status]).toEqual(['rejected', 'fulfilled'])
    await store.clear()
    expect([...idb.records.keys()]).toEqual(['this-tab'])
  })
})

describe('WebRecoveryStore: a source whose snapshot never arrived', () => {
  const srcKeys = () => [...idb.records.keys()].filter((k) => k.includes('#'))
  /** A page of another tab, which stores a source and no snapshot. */
  async function sourceOnly(tab: string): Promise<WebRecoveryStore> {
    sessionStorage.setItem('hew.recovery.tab', tab)
    const page = new WebRecoveryStore()
    await page.writeSource(bytes(3))
    sessionStorage.setItem('hew.recovery.tab', 'this-tab')
    return page
  }

  it('is removed by a later page once the page that stored it is gone', async () => {
    await sourceOnly('gone-tab')
    freshLocks()
    expect(await new WebRecoveryStore().list()).toEqual([])
    expect([...idb.records.keys()]).toEqual([])
  })

  it('is removed after a reload of the same tab', async () => {
    await sourceOnly('this-tab')
    freshLocks()
    await new WebRecoveryStore().list()
    expect([...idb.records.keys()]).toEqual([])
  })

  it('stays while its page lives, and the snapshot then joins it', async () => {
    const page = await sourceOnly('busy-tab')
    await new WebRecoveryStore().list()
    expect(idb.records.get('busy-tab#src')).toEqual(bytes(3))
    sessionStorage.setItem('hew.recovery.tab', 'busy-tab')
    await page.write(bytes(1), meta(1))
    expect(srcKeys()).toEqual(['busy-tab#src'])
    // With its snapshot it is a copy to recover, whatever became of the page.
    freshLocks()
    sessionStorage.setItem('hew.recovery.tab', 'this-tab')
    expect((await new WebRecoveryStore().list()).map((l) => l.slot)).toEqual(['busy-tab'])
    expect(idb.records.get('busy-tab#src')).toEqual(bytes(3))
  })

  it("stays when the page that asks is the one that stored it", async () => {
    const page = new WebRecoveryStore()
    await page.writeSource(bytes(3))
    await page.list()
    expect(idb.records.get('this-tab#src')).toEqual(bytes(3))
  })

  it('stays when nothing says whether its page is gone', async () => {
    // Stored by an earlier release, which left no word of its page.
    idb.records.set('old-tab#src', bytes(8))
    await new WebRecoveryStore().list()
    expect([...idb.records.keys()]).toEqual(['old-tab#src'])
  })

  it('stays when the browser has no Web Locks', async () => {
    vi.stubGlobal('navigator', {})
    await sourceOnly('gone-tab')
    await new WebRecoveryStore().list()
    expect(idb.records.get('gone-tab#src')).toEqual(bytes(3))
  })
})

describe('WebRecoveryStore: the abandoned-source scan reads only note records', () => {
  it('reads keys and the note values, never a snapshot or a source', async () => {
    sessionStorage.setItem('hew.recovery.tab', 'gone-tab')
    await new WebRecoveryStore().writeSource(bytes(3))
    sessionStorage.setItem('hew.recovery.tab', 'this-tab')
    idb.records.set('snap-tab', { bytes: bytes(1), meta: meta(2) })
    idb.records.set('snap-tab#src', bytes(4))
    freshLocks()

    // Log every read: the mode of its transaction, the operation and its key.
    const reads: { mode: unknown; op: string; key: unknown }[] = []
    const realOpen = idb.factory.open
    let wrapped = false
    idb.factory.open = (...args: Parameters<IDBFactory['open']>) => {
      const req = realOpen(...args)
      if (!wrapped) {
        wrapped = true
        const db = req.result as unknown as { transaction: (...a: unknown[]) => { objectStore: () => Record<string, (...a: unknown[]) => unknown> } }
        const realTransaction = db.transaction
        db.transaction = (name: unknown, mode: unknown) => {
          const tx = realTransaction(name, mode)
          const store = tx.objectStore()
          for (const op of ['get', 'getAll', 'getAllKeys']) {
            const real = store[op]
            store[op] = (...a: unknown[]) => {
              reads.push({ mode, op, key: a[0] })
              return real(...a)
            }
          }
          return tx
        }
      }
      return req
    }

    const page = new WebRecoveryStore() as unknown as { removeAbandonedSources(): Promise<void> }
    await page.removeAbandonedSources()

    const scan = reads.filter((r) => r.mode === 'readonly')
    expect(scan.map((r) => r.op)).not.toContain('getAll')
    expect(scan.filter((r) => r.op === 'get').map((r) => r.key)).toEqual(['gone-tab#src-page'])
    // The removal still happens, and the live snapshot is untouched.
    expect([...idb.records.keys()].sort()).toEqual(['snap-tab', 'snap-tab#src'])
  })
})
