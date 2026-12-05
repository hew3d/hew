/**
 * A minimal in-memory IndexedDB for the recovery-store tests: one database,
 * keyed records, transactions that commit as a whole or abort as a whole,
 * read-write transactions that run one after another, and two injectable
 * failures. A quota failure behaves as browsers do it:
 * every request succeeds and the transaction then ABORTS (`onabort` only).
 */

export interface IdbFake {
  /** The committed records. */
  records: Map<string, unknown>
  /** Abort any transaction that puts a key this returns true for. */
  quotaExceeded: ((key: string) => boolean) | null
  /** Make `indexedDB.open` fail. */
  blocked: boolean
  factory: IDBFactory
}

export function makeIdbFake(): IdbFake {
  const fake: IdbFake = {
    records: new Map(),
    quotaExceeded: null,
    blocked: false,
    factory: undefined as unknown as IDBFactory,
  }

  /** Settles when the read-write transactions created so far have ended. */
  let writers: Promise<void> = Promise.resolve()

  function transaction(_name?: string, mode?: IDBTransactionMode) {
    let staged = new Map<string, unknown>()
    let begun = false
    let end = () => {}
    const turn = mode === 'readwrite' ? writers : Promise.resolve()
    if (mode === 'readwrite') writers = new Promise<void>((resolve) => { end = resolve })
    const begin = turn.then(() => {
      staged = new Map(fake.records)
      begun = true
    })
    let pending = 0
    let overQuota = false
    let settle: ReturnType<typeof setTimeout> | undefined
    const tx = {
      error: null as DOMException | null,
      oncomplete: null as (() => void) | null,
      onerror: null as (() => void) | null,
      onabort: null as (() => void) | null,
      objectStore: () => store,
    }
    const scheduleSettle = () => {
      clearTimeout(settle)
      settle = setTimeout(() => {
        if (!begun || pending > 0) return
        // The next writer starts in a later task, after this one's events.
        setTimeout(end, 0)
        if (overQuota) {
          tx.error = new DOMException('quota', 'QuotaExceededError')
          tx.onabort?.()
          return
        }
        fake.records.clear()
        for (const [k, v] of staged) fake.records.set(k, v)
        tx.oncomplete?.()
      }, 0)
    }
    function request<T>(run: () => T) {
      const req = { result: undefined as T | undefined, error: null, onsuccess: null as (() => void) | null, onerror: null }
      pending += 1
      void begin.then(() => {
        req.result = run()
        pending -= 1
        req.onsuccess?.()
        scheduleSettle()
      })
      return req
    }
    const store = {
      get: (key: string) => request(() => staged.get(key)),
      getAll: () => request(() => [...staged.keys()].sort().map((k) => staged.get(k))),
      getAllKeys: () => request(() => [...staged.keys()].sort()),
      put: (value: unknown, key: string) => {
        if (fake.quotaExceeded?.(key) === true) overQuota = true
        return request(() => void staged.set(key, value))
      },
      delete: (key: string) => request(() => void staged.delete(key)),
      clear: () => request(() => staged.clear()),
    }
    void begin.then(scheduleSettle)
    return tx
  }

  const db = {
    objectStoreNames: { contains: () => true },
    createObjectStore: () => {},
    transaction,
    close: () => {},
  }
  fake.factory = {
    open: () => {
      const req = { result: db, error: null as Error | null, onsuccess: null as (() => void) | null, onerror: null as (() => void) | null, onupgradeneeded: null }
      queueMicrotask(() => {
        if (fake.blocked) {
          req.error = new Error('blocked')
          req.onerror?.()
        } else req.onsuccess?.()
      })
      return req
    },
  } as unknown as IDBFactory
  return fake
}
