/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
import { afterEach, describe, expect, it, vi } from 'vitest'
import { makeWebLibraryStore, type WebLibraryDeps } from './webLibraryStore'
import { FakeDir } from '../test/opfsFake'

/** A folder whose new files cannot be written (quota full, locked). */
class FullDir extends FakeDir {
  full = true
  override async getFileHandle(name: string, options?: { create?: boolean }) {
    const handle = await super.getFileHandle(name, options)
    if (!this.full) return handle
    return {
      ...handle,
      createWritable: async () => ({
        write: async (_data: ArrayBuffer) => {
          throw new Error('QuotaExceededError')
        },
        close: async () => {},
        abort: async () => {},
      }),
    }
  }
}

function deps(opfs: FakeDir, over: Partial<WebLibraryDeps> = {}): WebLibraryDeps {
  return {
    idb: undefined,
    opfsRoot: async () => opfs as unknown as FileSystemDirectoryHandle,
    pickDirectory: null,
    requestPersist: async () => true,
    channel: null,
    ...over,
  }
}

const bytes = (...v: number[]) => new Uint8Array(v)

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

describe('browser library store', () => {
  // Finding A-03: binding a folder switches, and says what was not copied.
  it('choosing a folder lists the items it could not copy, and a retry copies them', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const folder = new FullDir('Full Folder')
    const store = makeWebLibraryStore(deps(new FakeDir('opfs'), { pickDirectory: async () => folder as unknown as FileSystemDirectoryHandle }))
    await store.write('chair.hew', bytes(1))
    expect(await store.chooseFolder()).toBe('Full Folder')
    expect(await store.notCopied!()).toEqual({ from: null, names: ['chair.hew'] })
    folder.full = false
    await store.retryCopy!()
    expect(Array.from(await store.read('chair.hew'))).toEqual([1])
    expect(await store.notCopied!()).toBeNull()
  })

  // Finding A-06: a folder that cannot be read is not an empty Library.
  it('a category folder that cannot be read fails the listing', async () => {
    const opfs = new FakeDir('opfs')
    const library = new (class extends FakeDir {
      override async getDirectoryHandle(name: string, options?: { create?: boolean }) {
        if (name === 'Components') throw new DOMException('denied', 'NotAllowedError')
        return super.getDirectoryHandle(name, options)
      }
    })('library')
    opfs.dirs.set('library', library)
    await expect(makeWebLibraryStore(deps(opfs)).list()).rejects.toThrow('denied')
  })

  it('a damaged sources file is set aside, not deleted', async () => {
    const opfs = new FakeDir('opfs')
    const library = new FakeDir('library')
    opfs.dirs.set('library', library)
    library.files.set('.sources.json', { bytes: bytes(123), mtime: 1 })
    const store = makeWebLibraryStore(deps(opfs))
    await store.setAsideSources!()
    expect(await store.readSources()).toBeNull()
    expect(Array.from(library.files.get('.sources.json.damaged')!.bytes)).toEqual([123])
  })

  // Finding A-04: a failed write leaves an empty file that blocks every retry.
  it('a failed write leaves no empty item behind', async () => {
    const opfs = new FakeDir('opfs')
    const library = new FullDir('library')
    opfs.dirs.set('library', library)
    const store = makeWebLibraryStore(deps(opfs))
    await expect(store.write('chair.hew', bytes(1))).rejects.toThrow()
    expect((await store.list()).map((e) => e.fileName)).toEqual([])
  })

  // Finding A-08: two tabs writing different sources at once lose one of the entries.
  it('two tabs adding different sources at once both keep their entry', async () => {
    // A minimal cross-tab lock manager, so a locking fix has one to use.
    const tails = new Map<string, Promise<unknown>>()
    vi.stubGlobal('navigator', {
      locks: {
        request: (name: string, a: unknown, b?: unknown) => {
          const fn = (b ?? a) as (lock: unknown) => unknown
          const run = (tails.get(name) ?? Promise.resolve()).then(() => fn({ name }))
          tails.set(name, run.catch(() => {}))
          return run
        },
        query: async () => ({ held: [] }),
      },
    })
    const opfs = new FakeDir('opfs')
    const tabA = makeWebLibraryStore(deps(opfs))
    const tabB = makeWebLibraryStore(deps(opfs))
    await Promise.all([tabA.writeSources('github:a/one', { source: 'github:a/one' }), tabB.writeSources('github:a/two', { source: 'github:a/two' })])
    const file = JSON.parse(new TextDecoder().decode((await tabA.readSources())!)) as { sources: { source: string }[] }
    expect(file.sources.map((s) => s.source).sort()).toEqual(['github:a/one', 'github:a/two'])
  })

  // Finding A-29: a hand-named file is listed in the browser but can be neither opened nor deleted.
  it('a hand-named item with two dots in its name can be read and deleted', async () => {
    const opfs = new FakeDir('opfs')
    const library = new FakeDir('library')
    opfs.dirs.set('library', library)
    library.files.set('Chair v2..hew', { bytes: bytes(1), mtime: 1 })
    const store = makeWebLibraryStore(deps(opfs))
    expect((await store.list()).map((e) => e.fileName)).toEqual(['Chair v2..hew'])
    expect(Array.from(await store.read('Chair v2..hew'))).toEqual([1])
    await store.remove('Chair v2..hew')
    expect(await store.list()).toEqual([])
  })
})
