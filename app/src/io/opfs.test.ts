/**
 * A read that overlaps a write of the same file: the browser refuses the
 * file it had already opened, and a fresh one reads fine.
 */
import { describe, expect, it } from 'vitest'
import { readFileIn } from './opfs'

/** A directory whose one file fails its first `failures` reads with `error`. */
function dirFailing(failures: number, error: string) {
  const dir = {
    opened: 0,
    async getFileHandle() {
      return {
        async getFile() {
          dir.opened += 1
          const stale = dir.opened <= failures
          return {
            async arrayBuffer() {
              if (stale) throw new DOMException('the file could not be read', error)
              return new Uint8Array([1, 2, 3]).buffer
            },
          }
        },
      }
    },
  }
  return dir
}

const read = (dir: ReturnType<typeof dirFailing>) =>
  readFileIn(dir as unknown as FileSystemDirectoryHandle, 'part.hew')

describe('readFileIn', () => {
  it('opens the file again when it changed during the read', async () => {
    const dir = dirFailing(2, 'NotReadableError')
    await expect(read(dir)).resolves.toEqual(new Uint8Array([1, 2, 3]))
    expect(dir.opened).toBe(3)
  })

  it('gives up on a file that stays unreadable', async () => {
    const dir = dirFailing(Infinity, 'NotReadableError')
    await expect(read(dir)).rejects.toMatchObject({ name: 'NotReadableError' })
    expect(dir.opened).toBe(5)
  })

  it('reports any other failure at once', async () => {
    const dir = dirFailing(Infinity, 'NotAllowedError')
    await expect(read(dir)).rejects.toMatchObject({ name: 'NotAllowedError' })
    expect(dir.opened).toBe(1)
  })
})
