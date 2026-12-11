import { describe, it, expect } from 'vitest'
import { MAX_IMAGE_PIXELS, readImageInfo } from './imageInfo'
import { downscaleTarget, prepareImageForPlacement, type ImageResizer } from './imageInfo'

// Package P1 (ledger row image_too_large): a picture over 64 megapixels is
// downscaled in the app and placed, with a notice, instead of refused.

function pngHeader(w: number, h: number): Uint8Array {
  const b = [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 13, 0x49, 0x48, 0x44, 0x52]
  const be32 = (v: number) => [(v >>> 24) & 255, (v >>> 16) & 255, (v >>> 8) & 255, v & 255]
  return new Uint8Array([...b, ...be32(w), ...be32(h), 8, 6, 0, 0, 0])
}

/** A resizer that "encodes" a PNG of the requested size (header only). */
function fakeResizer(calls: Array<[number, number, number]>): ImageResizer {
  return async (_bytes, format, width, height) => {
    calls.push([format, width, height])
    return pngHeader(width, height)
  }
}

describe('downscaleTarget', () => {
  it('keeps the shape and lands at or under 64 megapixels', () => {
    for (const [w, h] of [[10000, 10800], [12000, 9000], [30000, 4000], [8001, 8000], [60000, 60000]]) {
      const t = downscaleTarget(w, h)
      expect(t.width * t.height).toBeLessThanOrEqual(MAX_IMAGE_PIXELS)
      expect(t.width).toBeGreaterThanOrEqual(1)
      expect(t.height).toBeGreaterThanOrEqual(1)
      // same aspect to within one pixel of rounding
      expect(Math.abs(t.width / t.height - w / h) / (w / h)).toBeLessThan(0.01)
      // not shrunk needlessly: within 2% of the cap
      expect(t.width * t.height).toBeGreaterThan(MAX_IMAGE_PIXELS * 0.98)
    }
  })
})

describe('prepareImageForPlacement', () => {
  it('places an over-cap picture downscaled, with a notice and no refusal', async () => {
    const calls: Array<[number, number, number]> = []
    const r = await prepareImageForPlacement(pngHeader(12000, 9000), fakeResizer(calls))
    expect(r.ok).toBe(true)
    if (!r.ok) return
    expect(calls).toHaveLength(1)
    expect(r.info.width * r.info.height).toBeLessThanOrEqual(MAX_IMAGE_PIXELS)
    expect(r.info.width / r.info.height).toBeCloseTo(12000 / 9000, 2)
    // the bytes handed on are the resized ones, and they read back cleanly
    expect(readImageInfo(r.bytes)).toEqual({ ok: true, info: r.info })
    expect(r.downscaledFrom).toEqual({ width: 12000, height: 9000 })
  })

  it('leaves a picture at the cap alone: same bytes, no notice, no resize', async () => {
    const calls: Array<[number, number, number]> = []
    const bytes = pngHeader(8000, 8000)
    const r = await prepareImageForPlacement(bytes, fakeResizer(calls))
    expect(calls).toHaveLength(0)
    expect(r).toEqual({
      ok: true, bytes, info: { format: 0, width: 8000, height: 8000 }, downscaledFrom: null,
    })
  })

  it('still reports an unreadable picture, and never reports ImageTooLarge', async () => {
    const calls: Array<[number, number, number]> = []
    const bad = await prepareImageForPlacement(new TextEncoder().encode('GIF89a....'), fakeResizer(calls))
    expect(bad).toEqual({ ok: false, code: 'ImageUnreadable' })
    for (const [w, h] of [[8001, 8000], [20000, 20000], [60000, 60000]]) {
      const r = await prepareImageForPlacement(pngHeader(w, h), fakeResizer([]))
      expect(r.ok).toBe(true)
    }
  })
})

describe('downscaleTarget: canvas dimension limit (track B, D6)', () => {
  it('never exceeds 32767 px on a side, even at extreme aspect ratios', () => {
    for (const [w, h] of [[100000, 1000], [1000, 100000], [200000, 400], [70000, 70000]]) {
      const t = downscaleTarget(w, h)
      expect(t.width, `${w}x${h} width`).toBeLessThanOrEqual(32767)
      expect(t.height, `${w}x${h} height`).toBeLessThanOrEqual(32767)
      expect(t.width * t.height).toBeLessThanOrEqual(MAX_IMAGE_PIXELS)
      expect(t.width).toBeGreaterThanOrEqual(1)
      expect(t.height).toBeGreaterThanOrEqual(1)
    }
  })
})

describe('downscaleTarget: aspect stays true under the side limit (fix round 2, R6)', () => {
  it.each([[40000, 1700], [100000, 2000], [1700, 40000], [60000, 1100]])(
    '%ix%i keeps its aspect within 1%, <= 64 MP, each side <= 32767',
    (w, h) => {
      const t = downscaleTarget(w, h)
      expect(t.width).toBeLessThanOrEqual(32767)
      expect(t.height).toBeLessThanOrEqual(32767)
      expect(t.width * t.height).toBeLessThanOrEqual(MAX_IMAGE_PIXELS)
      expect(Math.abs(t.width / t.height - w / h) / (w / h), `${w}x${h} -> ${t.width}x${t.height}`).toBeLessThan(0.01)
    },
  )
})
