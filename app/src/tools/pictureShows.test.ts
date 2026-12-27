/**
 * pictureShows — the decisions taken from what the engine reports. The
 * decode and upload themselves only exist in a real browser.
 */
import { afterEach, describe, expect, it, vi } from 'vitest'
import { pictureShows, type PictureProbe } from './pictureShows'

const probe = (over: Partial<PictureProbe> = {}): PictureProbe => ({
  decode: async () => ({ width: 64, height: 32 }) as unknown as HTMLImageElement,
  upload: () => 'uploaded',
  anyPixel: () => true,
  ...over,
})

const bytes = new Uint8Array([1])

describe('pictureShows', () => {
  it('shows a picture that decodes and uploads', async () => {
    expect(await pictureShows(bytes, 0, probe())).toBe(true)
  })

  it('does not show one the engine will not decode', async () => {
    expect(await pictureShows(bytes, 0, probe({ decode: async () => null }))).toBe(false)
  })

  it('does not show one whose upload the renderer rejects', async () => {
    expect(await pictureShows(bytes, 0, probe({ upload: () => 'rejected' }))).toBe(false)
  })

  it('does not show a JPEG that uploads with nothing in it', async () => {
    expect(await pictureShows(bytes, 1, probe({ anyPixel: () => false }))).toBe(false)
  })

  it('leaves a transparent PNG alone', async () => {
    expect(await pictureShows(bytes, 0, probe({ anyPixel: () => false }))).toBe(true)
  })

  it('judges nothing where the renderer cannot be asked', async () => {
    expect(await pictureShows(bytes, 1, probe({ upload: () => 'unknown', anyPixel: () => false }))).toBe(true)
    expect(await pictureShows(bytes, 0, null)).toBe(true)
  })
})

describe('the browser probe’s WebGL2 context', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
  })

  function setup(decodes: boolean, maxSize = 4096) {
    const loseContext = vi.fn()
    const gl = {
      MAX_TEXTURE_SIZE: 1,
      getParameter: () => maxSize,
      getExtension: () => ({ loseContext }),
    }
    vi.stubGlobal('document', { createElement: () => ({ getContext: () => gl }) })
    vi.stubGlobal('URL', Object.assign(class extends URL {}, { createObjectURL: () => 'blob:x', revokeObjectURL: () => {} }))
    vi.stubGlobal(
      'Image',
      class {
        width = 64
        height = 32
        onload: (() => void) | null = null
        onerror: (() => void) | null = null
        set src(_: string) {
          queueMicrotask(() => (decodes ? this.onload : this.onerror)?.())
        }
      },
    )
    return loseContext
  }

  it('is released when the picture will not decode', async () => {
    const loseContext = setup(false)
    expect(await pictureShows(bytes, 0)).toBe(false)
    expect(loseContext).toHaveBeenCalledTimes(1)
  })

  it('is released when the picture is over the texture limit', async () => {
    const loseContext = setup(true, 16)
    expect(await pictureShows(bytes, 0)).toBe(true)
    expect(loseContext).toHaveBeenCalledTimes(1)
  })
})
