import { afterEach, describe, expect, it, vi } from 'vitest'
import { memoryDirectory } from './memoryDirectory'
import { readFileIn, subdir, writeFileIn } from './opfs'

const bytes = (text: string) => new TextEncoder().encode(text)
const names = async (dir: FileSystemDirectoryHandle) => {
  const out: string[] = []
  for await (const [name] of dir.entries()) out.push(name)
  return out
}

describe('memoryDirectory', () => {
  it('keeps what was written, from a copy of the caller’s bytes', async () => {
    const dir = await memoryDirectory('').getDirectoryHandle('library', { create: true })
    const written = bytes('box')
    await writeFileIn(dir, 'a.hew', written)
    written[0] = 0
    expect(new TextDecoder().decode(await readFileIn(dir, 'a.hew'))).toBe('box')
  })

  it('fails with the names the stores read', async () => {
    const root = memoryDirectory('')
    await root.getDirectoryHandle('d', { create: true })
    await expect(root.getFileHandle('gone')).rejects.toMatchObject({ name: 'NotFoundError' })
    await expect(root.getFileHandle('d')).rejects.toMatchObject({ name: 'TypeMismatchError' })
    expect(await subdir(root, 'gone', false)).toBeNull()
  })

  it('removes a full folder only when asked to take what is in it', async () => {
    const root = memoryDirectory('')
    await writeFileIn(await root.getDirectoryHandle('d', { create: true }), 'f', bytes('x'))
    await expect(root.removeEntry('d')).rejects.toMatchObject({ name: 'InvalidModificationError' })
    await root.removeEntry('d', { recursive: true })
    expect(await names(root)).toEqual([])
  })
})

describe('originRoot', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
    vi.resetModules()
  })

  it('passes on a failure that does not come from a private window', async () => {
    const failure = new DOMException('disk', 'UnknownError')
    vi.stubGlobal('navigator', { storage: { getDirectory: () => Promise.reject(failure) } })
    // No IndexedDB to ask, so nothing says this is a private window.
    vi.stubGlobal('indexedDB', undefined)
    const { originRoot } = await import('./opfs')
    await expect(originRoot()).rejects.toBe(failure)
  })
})
