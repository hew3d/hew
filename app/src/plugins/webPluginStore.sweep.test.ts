/* oxlint-disable lingui/no-unlocalized-strings -- test data. */
/**
 * The sweep at store open: what a plugin with no install record left behind
 * (its `plugin-data/<id>/` and its `hew.plugin.<id>/` localStorage keys) is
 * removed, and nothing else ever is. A store instance sweeps no later than
 * its first `list()`, under the plugin lock, after a listing and a recovery
 * that both succeeded.
 *
 * Every case that must remove nothing then mends what it broke and opens the
 * store again, where the stranded data does go: so none of them passes
 * because there was never anything to sweep.
 */

import { beforeEach, describe, expect, it } from 'vitest'
import { requiresPreview } from '../test/requiresPreview'
import { FakeDir } from '../test/opfsFake'
import { fakeWasm, pluginFile, treeOf } from './testKit'
import { makeWebPluginStore, type LockProvider, type WebPluginStore } from './webPluginStore'

beforeEach((ctx) => requiresPreview(ctx, 'plugins'))

const GONE = 'com.example.gone'
const KEPT = 'com.example.one'
const TOKEN = '0123456789abcdef0123456789abcdef'

/** One browser profile: a file system, localStorage and a lock, over which a
 *  store can be opened again and again (each open is a new page). */
function profile() {
  const root = new FakeDir('opfs-root')
  const keys = new Map<string, string>()
  const logged: string[] = []
  /** What was removed while the lock was not held. */
  const unlocked: string[] = []
  let held = false
  let tail: Promise<unknown> = Promise.resolve()
  const locks: LockProvider = {
    request<T>(_name: string, callback: () => Promise<T>): Promise<T> {
      const run = tail.then(async () => {
        held = true
        try {
          return await callback()
        } finally {
          held = false
        }
      })
      tail = run.catch(() => undefined)
      return run
    },
  }
  const storage = {
    get length() {
      return keys.size
    },
    key: (i: number) => [...keys.keys()][i] ?? null,
    removeItem: (k: string) => {
      if (!held) unlocked.push(`key ${k}`)
      keys.delete(k)
    },
  }
  let tokens = 0
  const open = (withLocks = true): WebPluginStore =>
    makeWebPluginStore({
      wasm: async () => fakeWasm(),
      opfsRoot: async () => root as unknown as FileSystemDirectoryHandle,
      channel: null,
      storage,
      now: () => 1_000,
      token: () => String(++tokens).padStart(32, '0'),
      hewVersion: () => '1.5.0',
      locks: withLocks ? locks : null,
      log: (message: string) => void logged.push(message),
    })
  /** Notes any removal inside `dir` made without the lock. */
  const watch = (dir: FakeDir): void => {
    const remove = dir.removeEntry.bind(dir)
    dir.removeEntry = async (name, options) => {
      if (!held) unlocked.push(`${dir.name}/${name}`)
      return remove(name, options)
    }
  }
  return { root, keys, logged, unlocked, open, watch }
}

type Profile = ReturnType<typeof profile>

async function install(store: WebPluginStore, id: string): Promise<void> {
  const staged = await store.stageFile(pluginFile({ id }))
  if ((await store.commit(staged.token, true)) === null) throw new Error('expected an install')
}

async function dirAt(root: FakeDir, ...path: string[]): Promise<FakeDir> {
  let at = root
  for (const name of path) at = await at.getDirectoryHandle(name, { create: true })
  return at
}

function put(dir: FakeDir, name: string, text: string): void {
  dir.files.set(name, { bytes: new TextEncoder().encode(text), mtime: 1 })
}

/** Saved data and a localStorage key for `id`. */
async function leaveData(p: Profile, id: string): Promise<void> {
  put(await dirAt(p.root, 'plugin-data', id, 'documents'), '3f2c9107-5ed4-40a8-806b-1ec297405d83.json', '{"k":"v"}')
  put(await dirAt(p.root, 'plugin-data', id), 'usage.json', '{"bytes":4096}')
  p.keys.set(`hew.plugin.${id}/prefs`, 'x')
}

/** `KEPT` installed with data of its own, and `GONE`'s data with no record. */
async function seeded(): Promise<Profile> {
  const p = profile()
  await install(p.open(), KEPT)
  await leaveData(p, KEPT)
  await leaveData(p, GONE)
  p.keys.set(`hew.plugin.${GONE}/window%2Fmain`, 'y')
  p.keys.set('hew.settings.units', 'z')
  p.logged.length = 0
  return p
}

const snapshot = (p: Profile) => ({ files: treeOf(p.root).sort(), keys: [...p.keys.keys()].sort() })
const dataIds = (p: Profile): string[] => [...(p.root.dirs.get('plugin-data')?.dirs.keys() ?? [])].sort()
const keysOf = (p: Profile, id: string): string[] => [...p.keys.keys()].filter((k) => k.startsWith(`hew.plugin.${id}/`))

/** Opens the store and lists it; a read error may reject the list. */
async function openAndList(p: Profile, withLocks = true): Promise<void> {
  await p
    .open(withLocks)
    .list()
    .catch(() => undefined)
}

function expectSwept(p: Profile): void {
  expect(dataIds(p)).not.toContain(GONE)
  expect(keysOf(p, GONE)).toEqual([])
}

const readError = (what: string): Error => Object.assign(new Error(`NotReadableError: ${what}`), { name: 'NotReadableError' })

describe('the sweep at store open', () => {
  it('removes a stranded id\'s data and keys, keeps everything else, and logs it', async () => {
    const p = await seeded()
    const store = p.open()
    expect((await store.list()).map((l) => (l.kind === 'installed' ? l.installed.id : l.id))).toEqual([KEPT])
    expectSwept(p)
    expect(dataIds(p)).toEqual([KEPT])
    expect([...p.keys.keys()].sort()).toEqual([`hew.plugin.${KEPT}/prefs`, 'hew.settings.units'])
    expect(treeOf(p.root)).toContain(`plugin-data/${KEPT}/documents/3f2c9107-5ed4-40a8-806b-1ec297405d83.json`)
    expect(treeOf(p.root)).toContain(`plugins/${KEPT}/installed.json`)
    expect(p.logged.length).toBeGreaterThan(0)
    expect(p.logged.every((m) => m.includes(GONE))).toBe(true)
    // Nothing left to remove, nothing more said.
    p.logged.length = 0
    await openAndList(p)
    expect(p.logged).toEqual([])
  })

  it('logs each removal: data with no keys, and keys with no data', async () => {
    const p = profile()
    await install(p.open(), KEPT)
    put(await dirAt(p.root, 'plugin-data', 'com.example.only-data'), 'usage.json', '{"bytes":1}')
    p.keys.set('hew.plugin.com.example.only-keys/prefs', 'x')
    p.logged.length = 0
    await openAndList(p)
    expect(dataIds(p)).toEqual([])
    expect([...p.keys.keys()]).toEqual([])
    for (const id of ['com.example.only-data', 'com.example.only-keys']) {
      expect(p.logged.some((m) => m.includes(id)), id).toBe(true)
    }
  })

  it('tells com.example from com.example.one', async () => {
    const p = profile()
    await install(p.open(), 'com.example.one')
    await leaveData(p, 'com.example.one')
    await leaveData(p, 'com.example')
    await openAndList(p)
    expect(dataIds(p)).toEqual(['com.example.one'])
    expect([...p.keys.keys()]).toEqual(['hew.plugin.com.example.one/prefs'])
  })

  it('removes nothing it cannot put to a plugin id', async () => {
    const p = await seeded()
    await dirAt(p.root, 'plugin-data', 'not an id')
    await dirAt(p.root, 'plugin-data', 'single')
    put(await dirAt(p.root, 'plugin-data'), 'com.example.a-file', 'x')
    const odd = ['hew.plugin.com.example.gone.old-style', 'hew.plugin.single/x', 'hew.plugin./x', 'hew.pluginui.com.example.one/window/main', 'other.com.example.gone/x']
    for (const k of odd) p.keys.set(k, 'x')
    await openAndList(p)
    expectSwept(p)
    expect(dataIds(p)).toEqual([KEPT, 'not an id', 'single'])
    expect(p.root.dirs.get('plugin-data')!.files.has('com.example.a-file')).toBe(true)
    for (const k of odd) expect(p.keys.has(k), k).toBe(true)
  })

  it('keeps the data of a plugin whose record is there but cannot be understood', async () => {
    for (const record of ['{"schema":99,"id":"com.example.newer"}', 'not json']) {
      const p = await seeded()
      put(await dirAt(p.root, 'plugins', 'com.example.newer'), 'installed.json', record)
      await leaveData(p, 'com.example.newer')
      await openAndList(p)
      expect(dataIds(p), record).toContain('com.example.newer')
      expect(keysOf(p, 'com.example.newer'), record).toHaveLength(1)
      // The sweep did run: what no record names is gone.
      expectSwept(p)
    }
  })

  it('runs only under the plugin lock', async () => {
    const p = await seeded()
    p.watch(p.root)
    p.watch(p.root.dirs.get('plugin-data')!)
    await openAndList(p)
    expectSwept(p)
    expect(p.unlocked).toEqual([])
  })

  it('removes nothing where there are no Web Locks', async () => {
    const p = await seeded()
    const before = snapshot(p)
    await openAndList(p, false)
    expect(snapshot(p)).toEqual(before)
    await openAndList(p)
    expectSwept(p)
  })

  describe('an unreadable store deletes nothing', () => {
    /** `break_` makes one read fail and returns what mends it. */
    async function check(break_: (p: Profile) => () => void): Promise<void> {
      const p = await seeded()
      const before = snapshot(p)
      const mend = break_(p)
      await openAndList(p)
      mend()
      expect(snapshot(p)).toEqual(before)
      expect(p.logged.filter((m) => /remov|swe(e)?p?t/i.test(m) && m.includes(GONE))).toEqual([])
      await openAndList(p)
      expectSwept(p)
    }

    it('when plugins/ cannot be opened (which is not the same as its not being there)', () =>
      check((p) => {
        const real = p.root.getDirectoryHandle.bind(p.root)
        p.root.getDirectoryHandle = async (name, options) => {
          if (name === 'plugins') throw readError(name)
          return real(name, options)
        }
        return () => {
          p.root.getDirectoryHandle = real
        }
      }))

    it('when plugins/ cannot be listed', () =>
      check((p) => {
        const plugins = p.root.dirs.get('plugins')!
        const real = plugins.entries.bind(plugins)
        plugins.entries = async function* () {
          throw readError('plugins')
        }
        return () => {
          plugins.entries = real
        }
      }))

    it('when one plugin\'s folder cannot be opened', () =>
      check((p) => {
        const plugins = p.root.dirs.get('plugins')!
        const real = plugins.getDirectoryHandle.bind(plugins)
        plugins.getDirectoryHandle = async (name, options) => {
          if (name === KEPT) throw readError(name)
          return real(name, options)
        }
        return () => {
          plugins.getDirectoryHandle = real
        }
      }))

    it('when one record cannot be read', () =>
      check((p) => {
        const folder = p.root.dirs.get('plugins')!.dirs.get(KEPT)!
        const real = folder.getFileHandle.bind(folder)
        folder.getFileHandle = async (name, options) => {
          if (name === 'installed.json') throw readError(name)
          return real(name, options)
        }
        return () => {
          folder.getFileHandle = real
        }
      }))

    it('when plugin-data/ cannot be listed', () =>
      check((p) => {
        const data = p.root.dirs.get('plugin-data')!
        const real = data.entries.bind(data)
        data.entries = async function* () {
          throw readError('plugin-data')
        }
        return () => {
          data.entries = real
        }
      }))
  })

  describe('a swap-intent', () => {
    /** An update cut short after its copy was made whole: `KEPT`'s folder is
     *  gone and the `.old` copy, marked, holds it. */
    async function interrupted(): Promise<{ p: Profile; old: FakeDir }> {
      const p = await seeded()
      const plugins = p.root.dirs.get('plugins')!
      const folder = plugins.dirs.get(KEPT)!
      const old = await dirAt(plugins, '.staging', `${KEPT}-${TOKEN}.old`)
      for (const [name, file] of folder.files) old.files.set(name, file)
      for (const [name, dir] of folder.dirs) old.dirs.set(name, dir)
      put(old, '.swap-intent', '1\n')
      plugins.dirs.delete(KEPT)
      return { p, old }
    }

    it('is recovered first: the restored plugin keeps its data', async () => {
      const { p } = await interrupted()
      await openAndList(p)
      expect(treeOf(p.root)).toContain(`plugins/${KEPT}/installed.json`)
      expect(dataIds(p)).toContain(KEPT)
      expect(keysOf(p, KEPT)).toHaveLength(1)
      expectSwept(p)
    })

    it('deletes nothing while the recovery cannot be finished', async () => {
      const { p } = await interrupted()
      const plugins = p.root.dirs.get('plugins')!
      const real = plugins.getDirectoryHandle.bind(plugins)
      // The folder cannot be made again, so the copy cannot go back.
      plugins.getDirectoryHandle = async (name, options) => {
        if (name === KEPT && options?.create === true) throw new Error('QuotaExceededError')
        return real(name, options)
      }
      const before = snapshot(p)
      await openAndList(p)
      expect(snapshot(p)).toEqual(before)
      plugins.getDirectoryHandle = real
      await openAndList(p)
      expect(dataIds(p)).toEqual([KEPT])
      expectSwept(p)
    })

    it('deletes nothing while one is left that no recovery can use', async () => {
      const { p, old } = await interrupted()
      // The copy has the marker and no record: it cannot be restored from,
      // and what it was a copy of is not there either.
      const record = old.files.get('installed.json')!
      old.files.delete('installed.json')
      const before = snapshot(p)
      await openAndList(p)
      expect(snapshot(p)).toEqual(before)
      old.files.set('installed.json', record)
      await openAndList(p)
      expectSwept(p)
      expect(dataIds(p)).toEqual([KEPT])
    })

    it('is not what an abandoned staging folder is: that does not hold the sweep back', async () => {
      const p = await seeded()
      await dirAt(p.root, 'plugins', '.staging', `${KEPT}-${TOKEN}`)
      await openAndList(p)
      expectSwept(p)
      expect(dataIds(p)).toEqual([KEPT])
    })
  })
})
