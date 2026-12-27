/* oxlint-disable lingui/no-unlocalized-strings -- test fixtures */
/**
 * A change of Library folder never overwrites what the new folder holds, and
 * keeps naming what it did not copy until it has been copied.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { makeWebLibraryStore, type WebLibraryDeps } from './webLibraryStore'
import { FakeDir } from '../test/opfsFake'

const bytes = (...v: number[]) => new Uint8Array(v)

/** Refuses a subfolder where a plain file has the name, as a browser does. */
class StrictDir extends FakeDir {
  override async getDirectoryHandle(name: string, options?: { create?: boolean }) {
    if (this.files.has(name)) throw new DOMException(name, 'TypeMismatchError')
    return super.getDirectoryHandle(name, options)
  }
}

/** A folder that refuses new files under some names, at any depth. */
class Blocked extends FakeDir {
  constructor(name: string, readonly blocked: Set<string>) {
    super(name)
  }
  override async getDirectoryHandle(name: string, options?: { create?: boolean }) {
    let d = this.dirs.get(name)
    if (d === undefined && options?.create) {
      d = new Blocked(name, this.blocked)
      this.dirs.set(name, d)
    }
    return super.getDirectoryHandle(name, options)
  }
  override async getFileHandle(name: string, options?: { create?: boolean }) {
    if (options?.create && this.blocked.has(name)) throw new Error('QuotaExceededError')
    return super.getFileHandle(name, options)
  }
}

function setup(...folders: FakeDir[]) {
  const picks = [...folders]
  const deps: WebLibraryDeps = {
    idb: undefined,
    opfsRoot: async () => opfs as unknown as FileSystemDirectoryHandle,
    pickDirectory: async () => picks.shift() as unknown as FileSystemDirectoryHandle,
    requestPersist: async () => true,
    channel: null,
  }
  const opfs = new FakeDir('opfs')
  return makeWebLibraryStore(deps)
}

afterEach(() => vi.restoreAllMocks())

describe('a new folder that cannot be listed', () => {
  it('keeps its own files, and still copies what it does not have', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const target = new StrictDir('Target')
    target.files.set('Components', { bytes: bytes(0), mtime: 1 })
    const models = new FakeDir('Models')
    models.files.set('part.hew', { bytes: bytes(9), mtime: 1 })
    target.dirs.set('Models', models)
    target.files.set('loose.hew', { bytes: bytes(8), mtime: 1 })

    const store = setup(target)
    await store.write('Models/part.hew', bytes(1))
    await store.write('loose.hew', bytes(2))
    await store.write('Models/other.hew', bytes(3))
    await store.write('Components/chair.hew', bytes(4))
    expect(await store.chooseFolder()).toBe('Target')

    expect(Array.from(models.files.get('part.hew')!.bytes)).toEqual([9])
    expect(Array.from(target.files.get('loose.hew')!.bytes)).toEqual([8])
    expect(Array.from(models.files.get('other.hew')!.bytes)).toEqual([3])
    expect(await store.notCopied!()).toEqual({ from: null, names: ['Components/chair.hew'] })
  })
})

describe('a second change of folder that also leaves items behind', () => {
  it('still names the first ones, and a retry copies both', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const b = new Blocked('B', new Set(['x.hew']))
    const c = new Blocked('C', new Set(['x.hew', 'y.hew']))
    const store = setup(b, c)
    await store.write('x.hew', bytes(1))
    await store.chooseFolder()
    await store.write('y.hew', bytes(2))
    await store.chooseFolder()
    expect(await store.notCopied!()).toEqual({ from: 'B', names: ['y.hew'], earlier: [{ from: null, names: ['x.hew'] }] })

    // Still blocked: both stay listed.
    await store.retryCopy!()
    expect((await store.notCopied!())?.earlier).toEqual([{ from: null, names: ['x.hew'] }])

    c.blocked.clear()
    await store.retryCopy!()
    expect((await store.list()).map((e) => e.fileName).sort()).toEqual(['x.hew', 'y.hew'])
    expect(await store.notCopied!()).toBeNull()
  })

  it('lists an item once when the same source is copied from again', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const b = new Blocked('B', new Set(['x.hew']))
    const store = setup(b, b)
    await store.write('x.hew', bytes(1))
    await store.chooseFolder()
    await store.useBrowserStorage!()
    await store.chooseFolder()
    expect(await store.notCopied!()).toEqual({ from: null, names: ['x.hew'] })
  })
})

describe('a later change of folder that copies everything', () => {
  beforeEach(() => vi.spyOn(console, 'warn').mockImplementation(() => {}))

  it('no longer names what was left in the folder now in use', async () => {
    const a = new FakeDir('A')
    const b = new Blocked('B', new Set(['x.hew']))
    const store = setup(a, b, a)
    await store.chooseFolder()
    await store.write('x.hew', bytes(1))
    await store.chooseFolder()
    expect(await store.notCopied!()).toEqual({ from: 'A', names: ['x.hew'] })

    await store.chooseFolder()
    expect(await store.notCopied!()).toBeNull()
  })

  it('no longer names a source it has just copied in full', async () => {
    const b = new Blocked('B', new Set(['x.hew']))
    const c = new FakeDir('C')
    const store = setup(b, c)
    await store.write('x.hew', bytes(1))
    await store.chooseFolder()
    await store.useBrowserStorage!()
    await store.chooseFolder()
    expect(await store.notCopied!()).toBeNull()
  })

  it('keeps naming what is stranded in another folder', async () => {
    const b = new Blocked('B', new Set(['x.hew']))
    const c = new FakeDir('C')
    const store = setup(b, c)
    await store.write('x.hew', bytes(1))
    await store.chooseFolder()
    await store.write('y.hew', bytes(2))
    await store.chooseFolder()
    expect(await store.notCopied!()).toEqual({ from: null, names: ['x.hew'] })
  })
})

describe('a new folder whose sources file cannot be read', () => {
  /** A folder whose `.sources.json` exists but will not open for reading. */
  class Unreadable extends FakeDir {
    override async getFileHandle(name: string, options?: { create?: boolean }) {
      const handle = await super.getFileHandle(name, options)
      if (name !== '.sources.json' || options?.create) return handle
      return {
        ...handle,
        getFile: async (): Promise<never> => {
          throw new DOMException(name, 'NotReadableError')
        },
      }
    }
  }

  it('is not overwritten', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {})
    const target = new Unreadable('Target')
    target.files.set('.sources.json', { bytes: bytes(9), mtime: 1 })
    const store = setup(target)
    await store.writeSources!('s', { source: 's' })
    await store.chooseFolder()

    expect(Array.from(target.files.get('.sources.json')!.bytes)).toEqual([9])
  })

  it('still gets one when it has none', async () => {
    const target = new FakeDir('Target')
    const store = setup(target)
    await store.writeSources!('s', { source: 's' })
    await store.chooseFolder()

    expect(new TextDecoder().decode(target.files.get('.sources.json')!.bytes)).toContain('"s"')
  })
})
